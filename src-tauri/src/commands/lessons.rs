use crate::db::AppState;
use crate::models::{Lesson, LessonInput};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;
use validator::Validate;

mod activity_log;
mod archive;
mod overlaps;
mod repo;

pub(crate) use activity_log::{lesson_with_children, log_activity, log_lesson_diff};
pub(crate) use archive::{archive_rows, dedupe_exceptions_for_instance, exception_dedupe_done, run_exception_dedupe_migration};
pub use archive::{delete_lesson_series_from_instance, restore_lesson_archive};
pub(crate) use overlaps::{
    exception_row_ids, find_overlaps, find_overlaps_excluding_rows, overlap_error,
};
pub use overlaps::check_overlaps;
pub(crate) use repo::{
    delete_lesson_cascade, insert_reminders, lesson_display_name, lesson_display_names,
    load_lesson_by_id, reconcile_prepaid, resolve_lesson_color, row_to_lesson,
    save_lesson_students, student_names,
};
use repo::prepaid_flagged_students;

const LESSON_SELECT: &str = "SELECT id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, materials, materials_link, status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at, started_at";
#[tauri::command]
pub fn get_lessons(
    state: tauri::State<AppState>,
    from: String,
    to: String,
) -> Result<Vec<Lesson>, String> {
    state.pool.with_conn(|conn| {
        let mut stmt = conn
            .prepare(&format!(
                "{LESSON_SELECT} FROM lessons WHERE (start_at >= ?1 AND start_at <= ?2)
                 OR (recurrence_rule IS NOT NULL AND recurrence_rule != ''
                     AND (recurrence_parent_id IS NULL OR recurrence_parent_id = '')
                     AND start_at <= ?2)
                 OR (recurrence_parent_id IS NOT NULL AND recurrence_parent_id != ''
                     AND recurrence_instance_date IS NOT NULL
                     AND recurrence_instance_date >= ?1 AND recurrence_instance_date <= ?2)
                 ORDER BY start_at ASC"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![from, to], |row| row_to_lesson(conn, row))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    })
}
pub fn get_lessons_for_student(
    state: &AppState,
    student_id: &str,
    from: Option<String>,
    to: Option<String>,
) -> Result<Vec<Lesson>, String> {
    state.pool.with_conn(|conn| {
        if let (Some(f), Some(t)) = (from, to) {
            let mut stmt = conn
                .prepare(&format!(
                    "{LESSON_SELECT} FROM lessons l WHERE l.id IN (SELECT lesson_id FROM lesson_students WHERE student_id = ?1) AND l.start_at >= ?2 AND l.start_at <= ?3 ORDER BY l.start_at DESC"
                ))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![student_id, f, t], |row| row_to_lesson(conn, row))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
        } else {
            let mut stmt = conn
                .prepare(&format!(
                    "{LESSON_SELECT} FROM lessons l WHERE l.id IN (SELECT lesson_id FROM lesson_students WHERE student_id = ?1) ORDER BY l.start_at DESC"
                ))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![student_id], |row| row_to_lesson(conn, row))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
        }
    })
}
#[tauri::command]
pub fn get_lesson(state: tauri::State<AppState>, id: String) -> Result<Lesson, String> {
    state.pool.with_conn(|conn| load_lesson_by_id(conn, &id))
}

/// Expands recurring series into concrete instances over `[from_dt, to_dt]`
/// (instants). Generated instances get frontend-compatible `parent::ISO`
/// ids (`toISOString` format) and inherit every field from the parent row,
/// including students and reminders. Exceptions/singles keep their real ids.
pub(crate) fn expanded_lessons_in_range(
    conn: &Connection,
    from_dt: DateTime<Utc>,
    to_dt: DateTime<Utc>,
) -> Result<Vec<Lesson>, String> {
    let tz = crate::occurrences::timezone(conn);
    let occs = crate::occurrences::collect(
        conn,
        tz,
        from_dt.with_timezone(&tz).date_naive(),
        to_dt.with_timezone(&tz).date_naive(),
    )?;
    let mut out = Vec::with_capacity(occs.len());
    for occ in occs {
        // `collect` filters by local date; keep exact instant bounds like the frontend.
        if occ.start_utc < from_dt || occ.start_utc > to_dt {
            continue;
        }
        let mut lesson = load_lesson_by_id(conn, &occ.row_id)?;
        if let Some(iso) = &occ.instance_iso {
            lesson.id = format!("{}::{}", occ.row_id, iso);
            lesson.start_at = iso.clone();
            lesson.recurrence_instance_date = Some(iso.clone());
        }
        out.push(lesson);
    }
    Ok(out)
}

#[tauri::command]
pub fn get_expanded_lessons(
    state: tauri::State<AppState>,
    from: String,
    to: String,
) -> Result<Vec<Lesson>, String> {
    let from_dt = from
        .parse::<DateTime<Utc>>()
        .map_err(|e: chrono::ParseError| e.to_string())?;
    let to_dt = to
        .parse::<DateTime<Utc>>()
        .map_err(|e: chrono::ParseError| e.to_string())?;
    state.pool.with_conn(|conn| expanded_lessons_in_range(conn, from_dt, to_dt))
}
#[tauri::command]
pub fn create_lesson(
    state: tauri::State<AppState>,
    input: LessonInput,
) -> Result<Lesson, String> {
    if let Err(errors) = input.validate() {
        return Err(format!("Ошибка валидации: {}", errors));
    }

    if !input.force {
        let parent = input
            .recurrence_parent_id
            .as_ref()
            .filter(|s| !s.is_empty());
        let instance = input
            .recurrence_instance_date
            .as_ref()
            .filter(|s| !s.is_empty());
        let moved = match (parent, instance) {
            (Some(_), Some(inst)) => {
                match (
                    inst.parse::<DateTime<Utc>>(),
                    input.start_at.parse::<DateTime<Utc>>(),
                ) {
                    (Ok(slot), Ok(start)) => slot.timestamp() != start.timestamp(),
                    _ => true,
                }
            }
            _ => false,
        };
        if parent.is_none() || moved {
            let start: DateTime<Utc> = input
                .start_at
                .parse::<DateTime<Utc>>()
                .map_err(|e: chrono::ParseError| e.to_string())?;
            let exclude = match (parent, instance) {
                (Some(p), Some(inst)) => Some(format!("{p}::{inst}")),
                _ => None,
            };
            let overlaps = state.pool.with_conn(|conn| {
                // Exclude materialized exception rows for this slot — a second
                // move of the same slot must not collide with its own row.
                let extra = match (parent, instance) {
                    (Some(p), Some(inst)) => {
                        exception_row_ids(conn, p, inst, crate::occurrences::timezone(conn))?
                    }
                    _ => Vec::new(),
                };
                find_overlaps_excluding_rows(
                    conn,
                    start,
                    input.duration_minutes,
                    exclude.as_deref(),
                    &extra,
                )
            })?;
            if let Some(err) = overlap_error(&overlaps) {
                return Err(err);
            }
        }
    }

    // Exception for a series slot: update existing row instead of creating duplicates.
    if let (Some(parent_id), Some(instance_date)) = (
        input
            .recurrence_parent_id
            .as_ref()
            .filter(|s| !s.is_empty()),
        input
            .recurrence_instance_date
            .as_ref()
            .filter(|s| !s.is_empty()),
    ) {
        let existing_id = state.pool.with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
            let result = (|| -> Result<Option<String>, String> {
                let keep = dedupe_exceptions_for_instance(conn, parent_id, instance_date)?;
                let Some(keep_id) = keep else {
                    return Ok(None);
                };
                let student_name = student_names(conn, &input.students)?;
                let color = resolve_lesson_color(conn, &input.students, &input.color);
                let now = Utc::now().to_rfc3339();
                conn.execute(
                    "UPDATE lessons SET student_name=?2, subject=?3, start_at=?4, duration_minutes=?5, cost=?6, currency=?7, link=?8, notes=?9, materials=?10, materials_link=?11, status=?12, payment_status=?13, recurrence_rule=?14, recurrence_parent_id=?15, recurrence_instance_date=?16, color=?17, updated_at=?18 WHERE id=?1",
                    params![
                        keep_id,
                        student_name,
                        input.subject,
                        input.start_at,
                        input.duration_minutes,
                        input.cost,
                        input.currency,
                        input.link,
                        input.notes,
                        input.materials,
                        input.materials_link,
                        input.status,
                        input.payment_status,
                        Option::<String>::None,
                        input.recurrence_parent_id,
                        input.recurrence_instance_date,
                        color,
                        now,
                    ],
                )
                .map_err(|e| e.to_string())?;
                let pre_flagged = prepaid_flagged_students(conn, &keep_id);
                save_lesson_students(
                    conn,
                    &keep_id,
                    &input.students,
                    input.cost,
                    input.currency.clone(),
                    &input.payment_status,
                )?;
                insert_reminders(conn, &keep_id, &input.reminders)?;
                reconcile_prepaid(conn, &keep_id, &pre_flagged)?;
                Ok(Some(keep_id))
            })();
            match result {
                Ok(v) => {
                    conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
                    Ok(v)
                }
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(e)
                }
            }
        })?;
        if let Some(id) = existing_id {
            return get_lesson(state, id);
        }
    }

    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            let student_name = student_names(conn, &input.students)?;
            let color = resolve_lesson_color(conn, &input.students, &input.color);
            conn.execute(
                "INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, materials, materials_link, status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
                params![
                    id,
                    student_name,
                    input.subject,
                    input.start_at,
                    input.duration_minutes,
                    input.cost,
                    input.currency,
                    input.link,
                    input.notes,
                    input.materials,
                    input.materials_link,
                    input.status,
                    input.payment_status,
                    input.recurrence_rule,
                    input.recurrence_parent_id,
                    input.recurrence_instance_date,
                    color,
                    now,
                    now,
                ],
            )
            .map_err(|e| e.to_string())?;
            save_lesson_students(
                conn,
                &id,
                &input.students,
                input.cost,
                input.currency.clone(),
                &input.payment_status,
            )?;
            insert_reminders(conn, &id, &input.reminders)?;
            reconcile_prepaid(conn, &id, &[])?;
            if let Some(parent_id) = input.recurrence_parent_id.as_deref() {
                // Instance override of a series slot: diff against the parent template
                // (the slot's own start is its instance date).
                let parent: Option<(String, String)> = conn
                    .query_row(
                        "SELECT status, payment_status FROM lessons WHERE id = ?1",
                        params![parent_id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .ok();
                let (ps, pp) = parent.unwrap_or_else(|| ("scheduled".into(), "unpaid".into()));
                let old_start = input.recurrence_instance_date.as_deref().unwrap_or(&input.start_at);
                let logged = log_lesson_diff(
                    conn, &id, &student_name,
                    (&ps, &pp, old_start),
                    (&input.status, &input.payment_status, &input.start_at),
                    input.recurrence_instance_date.as_deref(),
                );
                if !logged {
                    log_activity(conn, "lesson", "updated", Some(&id), Some(&student_name), None, None, None, input.recurrence_instance_date.as_deref());
                }
            } else {
                log_activity(
                    conn,
                    "lesson",
                    "created",
                    Some(&id),
                    Some(&student_name),
                    Some("start_at"),
                    None,
                    Some(&input.start_at),
                    input.recurrence_rule.as_deref(),
                );
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
                Ok(())
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })?;
    get_lesson(state, id)
}
/// "This and following": cuts the series at the selected slot and starts the
/// new series from it — one transaction (see `domain::schedule_mutations`).
#[tauri::command]
pub fn split_lesson_series(
    state: tauri::State<AppState>,
    parent_id: String,
    instance_date: String,
    input: LessonInput,
    rule_override: Option<String>,
) -> Result<Lesson, String> {
    if let Err(errors) = input.validate() {
        return Err(format!("Ошибка валидации: {}", errors));
    }
    let receipt = state.pool.with_conn(|conn| {
        crate::domain::schedule_mutations::split_series(
            conn,
            &crate::domain::schedule_mutations::SplitRequest {
                parent_id: &parent_id,
                instance_date: &instance_date,
                template: &input,
                rule_override: rule_override.as_deref(),
            },
        )
    })?;
    get_lesson(state, receipt.new_parent_id)
}

#[tauri::command]
pub fn update_lesson(
    state: tauri::State<AppState>,
    id: String,
    input: LessonInput,
) -> Result<Lesson, String> {
    if let Err(errors) = input.validate() {
        return Err(format!("Ошибка валидации: {}", errors));
    }
    if !input.force {
        let stored: Option<(String, i64)> = state.pool.with_conn(|conn| {
            conn.query_row(
                "SELECT start_at, duration_minutes FROM lessons WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())
        })?;
        if let Some((old_start, old_duration)) = stored {
            let changed = old_duration != input.duration_minutes
                || match (
                    old_start.parse::<DateTime<Utc>>(),
                    input.start_at.parse::<DateTime<Utc>>(),
                ) {
                    (Ok(a), Ok(b)) => a.timestamp() != b.timestamp(),
                    _ => old_start != input.start_at,
                };
            if changed {
                let start: DateTime<Utc> = input
                    .start_at
                    .parse::<DateTime<Utc>>()
                    .map_err(|e: chrono::ParseError| e.to_string())?;
                let overlaps = state.pool.with_conn(|conn| {
                    find_overlaps(conn, start, input.duration_minutes, Some(id.as_str()))
                })?;
                if let Some(err) = overlap_error(&overlaps) {
                    return Err(err);
                }
            }
        }
    }
    let now = Utc::now().to_rfc3339();
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            let student_name = student_names(conn, &input.students)?;
            let color = resolve_lesson_color(conn, &input.students, &input.color);
            let old: Option<(String, String, String)> = conn
                .query_row(
                    "SELECT status, payment_status, start_at FROM lessons WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            conn.execute(
                "UPDATE lessons SET student_name=?2, subject=?3, start_at=?4, duration_minutes=?5, cost=?6, currency=?7, link=?8, notes=?9, materials=?10, materials_link=?11, status=?12, payment_status=?13, recurrence_rule=?14, recurrence_parent_id=?15, recurrence_instance_date=?16, color=?17, updated_at=?18 WHERE id=?1",
                params![
                    id,
                    student_name,
                    input.subject,
                    input.start_at,
                    input.duration_minutes,
                    input.cost,
                    input.currency,
                    input.link,
                    input.notes,
                    input.materials,
                    input.materials_link,
                    input.status,
                    input.payment_status,
                    input.recurrence_rule,
                    input.recurrence_parent_id,
                    input.recurrence_instance_date,
                    color,
                    now,
                ],
            )
            .map_err(|e| e.to_string())?;
            let pre_flagged = prepaid_flagged_students(conn, &id);
            save_lesson_students(
                conn,
                &id,
                &input.students,
                input.cost,
                input.currency.clone(),
                &input.payment_status,
            )?;
            conn.execute("DELETE FROM reminders WHERE lesson_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            insert_reminders(conn, &id, &input.reminders)?;
            reconcile_prepaid(conn, &id, &pre_flagged)?;
            let logged = old.as_ref().is_some_and(|(s, p, st)| {
                log_lesson_diff(
                    conn, &id, &student_name,
                    (s, p, st),
                    (&input.status, &input.payment_status, &input.start_at),
                    input.recurrence_instance_date.as_deref(),
                )
            });
            if !logged {
                log_activity(conn, "lesson", "updated", Some(&id), Some(&student_name), None, None, None, input.recurrence_instance_date.as_deref());
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
                Ok(())
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })?;
    get_lesson(state, id)
}
#[tauri::command]
pub fn delete_lesson(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            let meta: Option<(String, String)> = conn
                .query_row(
                    "SELECT student_name, start_at FROM lessons WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            let meta = meta.map(|(n, s)| {
                (lesson_display_name(conn, &id, &n).unwrap_or(n), s)
            });
            let ids = lesson_with_children(conn, &id);
            let archive_id = archive_rows(conn, "delete", &ids)?;
            conn.execute(
                "DELETE FROM lessons WHERE id = ?1 OR recurrence_parent_id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
            let (name, start) = meta.unzip();
            log_activity(
                conn, "lesson", "deleted", Some(&id), name.as_deref(),
                Some("start_at"), start.as_deref(), None,
                if archive_id.is_empty() { None } else { Some(&archive_id) },
            );
            Ok(())
        })();
        match result {
            Ok(()) => conn.execute_batch("COMMIT").map_err(|e| e.to_string()),
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })
}

#[tauri::command]
pub fn delete_lesson_series(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            // Resolve the series root: parent id for exceptions, own id otherwise.
            let root: String = conn
                .query_row(
                    "SELECT COALESCE(NULLIF(recurrence_parent_id, ''), id) FROM lessons WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let meta: Option<(String, String, Option<String>)> = conn
                .query_row(
                    "SELECT student_name, start_at, recurrence_rule FROM lessons WHERE id = ?1",
                    params![root],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let meta = meta.map(|(n, s, r)| {
                (lesson_display_name(conn, &root, &n).unwrap_or(n), s, r)
            });
            let ids = lesson_with_children(conn, &root);
            let archive_id = archive_rows(conn, "series_delete", &ids)?;
            conn.execute(
                "DELETE FROM lessons WHERE id = ?1 OR recurrence_parent_id = ?1",
                params![root],
            )
            .map_err(|e| e.to_string())?;
            let (name, start, rule) = match meta {
                Some((n, s, r)) => (Some(n), Some(s), r),
                None => (None, None, None),
            };
            log_activity(
                conn, "lesson", "series_deleted", Some(&root), name.as_deref(),
                Some("start_at"), start.as_deref(), rule.as_deref(),
                if archive_id.is_empty() { None } else { Some(&archive_id) },
            );
            Ok(())
        })();
        match result {
            Ok(()) => conn.execute_batch("COMMIT").map_err(|e| e.to_string()),
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })
}
const LESSON_COLS: &str = "id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at, materials, materials_link";

/// Logs field-level diffs (status / payment / start) between `old` and `new`.
/// Returns true if anything was logged.
#[tauri::command]
pub fn update_lesson_status(
    state: tauri::State<AppState>,
    id: String,
    status: String,
    payment_status: Option<String>,
) -> Result<Lesson, String> {
    let now = Utc::now().to_rfc3339();
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<(), String> {
            let old: Option<(String, String, String)> = conn
                .query_row(
                    "SELECT student_name, status, payment_status FROM lessons WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .ok();
            let old = old.map(|(n, st, ps)| {
                (lesson_display_name(conn, &id, &n).unwrap_or(n), st, ps)
            });
            if let Some(ps) = payment_status.clone() {
                conn.execute(
                    "UPDATE lessons SET status = ?2, payment_status = ?3, updated_at = ?4 WHERE id = ?1",
                    params![id, status, ps, now],
                )
                .map_err(|e| e.to_string())?;
                conn.execute(
                    "UPDATE lesson_students SET payment_status = ?2 WHERE lesson_id = ?1",
                    params![id, ps],
                )
                .map_err(|e| e.to_string())?;
                log_activity(
                    conn,
                    "lesson",
                    "payment_changed",
                    Some(&id),
                    old.as_ref().map(|o| o.0.as_str()),
                    Some("payment_status"),
                    old.as_ref().map(|o| o.2.as_str()),
                    Some(&ps),
                    None,
                );
            } else {
                conn.execute(
                    "UPDATE lessons SET status = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, status, now],
                )
                .map_err(|e| e.to_string())?;
            }
            log_activity(
                conn,
                "lesson",
                "status_changed",
                Some(&id),
                old.as_ref().map(|o| o.0.as_str()),
                Some("status"),
                old.as_ref().map(|o| o.1.as_str()),
                Some(&status),
                None,
            );
            reconcile_prepaid(conn, &id, &[])?;
            Ok(())
        })();
        match result {
            Ok(()) => conn.execute_batch("COMMIT").map_err(|e| e.to_string()),
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    })?;
    get_lesson(state, id)
}
pub(crate) fn setting_timezone(conn: &rusqlite::Connection) -> String {
    conn.query_row(
        "SELECT value FROM settings WHERE key = 'timezone'",
        [],
        |r| r.get::<_, String>(0),
    )
    .unwrap_or_else(|_| "Europe/Moscow".to_string())
}

fn today_bounds_in_tz(tz_name: &str) -> Result<(DateTime<Utc>, DateTime<Utc>), String> {
    use chrono::TimeZone;
    use chrono_tz::Tz;

    let tz: Tz = tz_name.parse().unwrap_or(chrono_tz::Europe::Moscow);
    let now_local = Utc::now().with_timezone(&tz);
    let date = now_local.date_naive();
    let from_local = tz
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .ok_or_else(|| "Некорректное начало дня".to_string())?;
    let to_local = tz
        .from_local_datetime(&date.and_hms_opt(23, 59, 59).unwrap())
        .single()
        .ok_or_else(|| "Некорректный конец дня".to_string())?;
    Ok((from_local.with_timezone(&Utc), to_local.with_timezone(&Utc)))
}

#[tauri::command]
pub fn get_today_lessons(state: tauri::State<AppState>) -> Result<Vec<Lesson>, String> {
    let (from, to) = state.pool.with_conn(|conn| {
        let tz = setting_timezone(conn);
        today_bounds_in_tz(&tz)
    })?;
    get_lessons(state, from.to_rfc3339(), to.to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    fn insert_lesson(
        conn: &Connection,
        id: &str,
        student_name: &str,
        start_at_rfc3339: &str,
        duration_minutes: i64,
        status: &str,
    ) {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, status, payment_status, created_at, updated_at)
             VALUES (?1, ?2, 'Math', ?3, ?4, ?5, 'unpaid', ?6, ?6)",
            params![id, student_name, start_at_rfc3339, duration_minutes, status, now],
        )
        .unwrap();
    }

    #[expect(clippy::too_many_arguments, reason = "test fixture builder; one argument per lesson column")]
    fn insert_lesson_ex(
        conn: &Connection,
        id: &str,
        student_name: &str,
        start_at: &str,
        status: &str,
        rule: Option<&str>,
        parent: Option<&str>,
        instance_date: Option<&str>,
    ) {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, status, payment_status,
                                  recurrence_rule, recurrence_parent_id, recurrence_instance_date, created_at, updated_at)
             VALUES (?1, ?2, 'Math', ?3, 60, ?4, 'unpaid', ?5, ?6, ?7, ?8, ?8)",
            params![id, student_name, start_at, status, rule, parent, instance_date, now],
        )
        .unwrap();
    }

    fn insert_student(conn: &Connection, id: &str, name: &str) {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO students (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![id, name, now],
        )
        .unwrap();
    }

    fn expanded_ids(conn: &Connection, from: &str, to: &str) -> Vec<String> {
        expanded_lessons_in_range(
            conn,
            from.parse().unwrap(),
            to.parse().unwrap(),
        )
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect()
    }

    fn member(id: &str, cost: f64, payment: Option<&str>) -> crate::models::LessonStudentInput {
        crate::models::LessonStudentInput {
            student_id: id.into(),
            cost: Some(cost),
            currency: Some("USD".into()),
            payment_status: payment.map(String::from),
        }
    }

    fn group_debts(conn: &Connection) -> Vec<(String, f64)> {
        let mut d: Vec<(String, f64)> = crate::commands::finance::debt_lessons(conn)
            .unwrap()
            .into_iter()
            .map(|e| (e.student_id, e.cost))
            .collect();
        d.sort_by(|a, b| a.0.cmp(&b.0));
        d
    }

    #[test]
    fn replacement_with_explicit_member_payments_keeps_group_debt() {
        let conn = test_conn();
        insert_student(&conn, "A", "Anna");
        insert_student(&conn, "B", "Boris");
        insert_lesson(&conn, "g1", "Anna, Boris", "2026-11-02T10:00:00Z", 60, "completed");
        save_lesson_students(&conn, "g1", &[member("A", 100.0, Some("paid")), member("B", 80.0, Some("unpaid"))], None, None, "unpaid").unwrap();
        assert_eq!(group_debts(&conn), vec![("B".to_string(), 80.0)]);

        // Notes-only edit: the form now resends each member's stored status.
        save_lesson_students(&conn, "g1", &[member("A", 100.0, Some("paid")), member("B", 80.0, Some("unpaid"))], None, None, "unpaid").unwrap();
        assert_eq!(group_debts(&conn), vec![("B".to_string(), 80.0)]);
    }

    #[test]
    fn replacement_with_null_member_payment_follows_lesson_status() {
        // Documented replacement semantics: null = take the lesson-level status.
        // This is what the form used to send for every edit (F03).
        let conn = test_conn();
        insert_student(&conn, "A", "Anna");
        insert_student(&conn, "B", "Boris");
        insert_lesson(&conn, "g1", "Anna, Boris", "2026-11-02T10:00:00Z", 60, "completed");
        save_lesson_students(&conn, "g1", &[member("A", 100.0, None), member("B", 80.0, None)], None, None, "unpaid").unwrap();
        assert_eq!(group_debts(&conn), vec![("A".to_string(), 100.0), ("B".to_string(), 80.0)]);
    }

    #[test]
    fn repro_dec4_exception_slot_overlap() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Test");
        insert_lesson_ex(&conn, "p1", "Test", "2026-10-30T13:00:00.000Z", "scheduled", Some("FREQ=WEEKLY;BYDAY=FR"), None, None);
        insert_lesson_ex(&conn, "ex_oct30", "Test", "2026-10-30T13:00:00.000Z", "completed", None, Some("p1"), Some("2026-10-30T13:00:00.000Z"));
        insert_lesson_ex(&conn, "ex_target", "Test", "2026-12-04T13:00:00.000Z", "completed", None, Some("p1"), Some("2026-12-04T13:00:00.000Z"));
        let start = "2026-12-04T13:00:00.000Z".parse::<DateTime<Utc>>().unwrap();
        let overlaps = crate::commands::lessons::overlaps::find_overlaps(&conn, start, 60, Some("ex_target")).unwrap();
        eprintln!("OVERLAPS: {:?}", overlaps.iter().map(|o| (&o.id, &o.student_name, &o.start_at)).collect::<Vec<_>>());
        assert!(overlaps.is_empty(), "unexpected overlap blocking the save");
    }

    #[test]
    fn expanded_weekly_generates_frontend_ids() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Ivan");
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        conn.execute(
            "INSERT INTO lesson_students (lesson_id, student_id, cost, currency, payment_status)
             VALUES ('p1', 's1', 100.0, 'USD', 'unpaid')",
            [],
        )
        .unwrap();

        let out = expanded_lessons_in_range(
            &conn,
            "2026-03-09T00:00:00Z".parse().unwrap(),
            "2026-03-22T23:59:59Z".parse().unwrap(),
        )
        .unwrap();
        let ids: Vec<&str> = out.iter().map(|l| l.id.as_str()).collect();
        // The Mar 23 slot falls outside the instant range (local date boundary).
        assert_eq!(
            ids,
            ["p1::2026-03-09T10:00:00.000Z", "p1::2026-03-16T10:00:00.000Z"]
        );
        let inst = &out[0];
        assert_eq!(inst.start_at, "2026-03-09T10:00:00.000Z");
        assert_eq!(
            inst.recurrence_instance_date.as_deref(),
            Some("2026-03-09T10:00:00.000Z")
        );
        // Generated instances keep the parent's rule and null parent — like `{...parent}`.
        assert_eq!(inst.recurrence_rule.as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(inst.recurrence_parent_id, None);
        assert_eq!(inst.students.len(), 1);
        assert_eq!(inst.students[0].student_id, "s1");
    }

    #[test]
    fn expanded_respects_count_and_exclusive_until() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "pc",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY;COUNT=2"),
            None,
            None,
        );
        insert_lesson_ex(
            &conn,
            "pu",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY;UNTIL=2026-03-16T10:00:00.000Z"),
            None,
            None,
        );
        let ids = expanded_ids(&conn, "2026-03-01T00:00:00Z", "2026-04-30T23:59:59Z");
        assert_eq!(
            ids,
            [
                "pc::2026-03-09T10:00:00.000Z",
                "pu::2026-03-09T10:00:00.000Z",
                "pc::2026-03-16T10:00:00.000Z",
            ]
        );
    }

    #[test]
    fn expanded_byday_emits_each_weekday() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "pb",
            "Ivan",
            "2026-03-09T10:00:00Z", // Monday
            "scheduled",
            Some("FREQ=WEEKLY;BYDAY=MO,WE"),
            None,
            None,
        );
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-15T23:59:59Z");
        assert_eq!(
            ids,
            ["pb::2026-03-09T10:00:00.000Z", "pb::2026-03-11T10:00:00.000Z"]
        );
    }

    #[test]
    fn expanded_applies_moved_exception_and_suppresses_slot() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        // Slot Mar 16 moved to Mar 17.
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-17T10:00:00Z",
            "scheduled",
            None,
            Some("p1"),
            Some("2026-03-16T10:00:00.000Z"),
        );
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-22T23:59:59Z");
        assert_eq!(ids, ["p1::2026-03-09T10:00:00.000Z", "e1"]);
    }

    #[test]
    fn expanded_shows_cancelled_exception_slot() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-16T10:00:00Z",
            "cancelled",
            None,
            Some("p1"),
            Some("2026-03-16T10:00:00.000Z"),
        );
        // Cancelled stays visible in the schedule (finance/overlaps filter it).
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-22T23:59:59Z");
        assert_eq!(ids, ["p1::2026-03-09T10:00:00.000Z", "e1"]);
    }

    #[test]
    fn expanded_dedupes_cancelled_exception_against_same_slot_row() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-16T10:00:00Z",
            "cancelled",
            None,
            Some("p1"),
            Some("2026-03-16T10:00:00.000Z"),
        );
        // A standalone lesson at the same student+instant — the slot shows
        // one card (the real row), not a cancelled exception duplicate.
        insert_lesson_ex(
            &conn,
            "s1",
            "Ivan",
            "2026-03-16T10:00:00Z",
            "cancelled",
            None,
            None,
            None,
        );
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-22T23:59:59Z");
        assert_eq!(ids, ["p1::2026-03-09T10:00:00.000Z", "s1"]);
    }

    #[test]
    fn expanded_picks_best_exception_for_slot() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        // Two rows claim the Mar 16 slot; completed outranks cancelled.
        insert_lesson_ex(
            &conn,
            "e_cancel",
            "Ivan",
            "2026-03-16T10:00:00Z",
            "cancelled",
            None,
            Some("p1"),
            Some("2026-03-16T10:00:00.000Z"),
        );
        insert_lesson_ex(
            &conn,
            "e_done",
            "Ivan",
            "2026-03-16T10:00:00Z",
            "completed",
            None,
            Some("p1"),
            Some("2026-03-16T10:00:00.000Z"),
        );
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-22T23:59:59Z");
        // The read model picks the best row per slot without deleting others.
        assert_eq!(ids, ["p1::2026-03-09T10:00:00.000Z", "e_done"]);
    }

    #[test]
    fn expanded_emits_leftover_exception_inside_range() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        // Exception anchored to a slot beyond the window but moved inside it.
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-20T10:00:00Z",
            "scheduled",
            None,
            Some("p1"),
            Some("2026-04-06T10:00:00.000Z"),
        );
        let ids = expanded_ids(&conn, "2026-03-09T00:00:00Z", "2026-03-22T23:59:59Z");
        assert_eq!(ids, ["p1::2026-03-09T10:00:00.000Z", "p1::2026-03-16T10:00:00.000Z", "e1"]);
    }

    fn lesson_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM lessons", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn date_only_slots_on_different_days_are_not_deduped() {
        let conn = test_conn();
        insert_lesson_ex(&conn, "p1", "Ivan", "2026-11-02T10:00:00Z", "scheduled", Some("FREQ=WEEKLY;BYDAY=MO"), None, None);
        insert_lesson_ex(&conn, "e9", "Ivan", "2026-11-09T10:00:00Z", "completed", None, Some("p1"), Some("2026-11-09"));
        insert_lesson_ex(&conn, "e16", "Ivan", "2026-11-16T10:00:00Z", "completed", None, Some("p1"), Some("2026-11-16"));
        insert_lesson_ex(&conn, "bad", "Ivan", "2026-11-23T10:00:00Z", "scheduled", None, Some("p1"), Some("not-a-date"));
        assert_eq!(lesson_count(&conn), 4);

        // Plain reads must never delete rows.
        let ids = expanded_ids(&conn, "2026-11-01T00:00:00Z", "2026-11-30T23:59:59Z");
        assert_eq!(lesson_count(&conn), 4);
        assert!(ids.contains(&"e9".to_string()));
        assert!(ids.contains(&"e16".to_string()));

        // Startup diagnostics: reports the invalid key, deletes nothing.
        let report = crate::domain::identity::scan_exception_slots(&conn, chrono_tz::UTC).unwrap();
        assert_eq!(lesson_count(&conn), 4);
        assert!(report.duplicates.is_empty());
        assert_eq!(report.invalid.len(), 1);
        assert_eq!(report.invalid[0].row_id, "bad");
    }

    fn slot_fixture(conn: &Connection) {
        insert_lesson_ex(conn, "p1", "Ivan", "2026-11-02T10:00:00Z", "scheduled", Some("FREQ=WEEKLY;BYDAY=MO"), None, None);
        // Same slot (Nov 9) stored in two formats.
        insert_lesson_ex(conn, "dupA", "Ivan", "2026-11-09T10:00:00Z", "completed", None, Some("p1"), Some("2026-11-09T10:00:00.000Z"));
        insert_lesson_ex(conn, "dupB", "Ivan", "2026-11-09T10:00:00Z", "scheduled", None, Some("p1"), Some("2026-11-09"));
        insert_lesson_ex(conn, "e16", "Ivan", "2026-11-16T10:00:00Z", "completed", None, Some("p1"), Some("2026-11-16"));
        insert_lesson_ex(conn, "bad", "Ivan", "2026-11-23T10:00:00Z", "scheduled", None, Some("p1"), Some("not-a-date"));
    }

    #[test]
    fn scan_groups_only_true_slot_duplicates() {
        let conn = test_conn();
        slot_fixture(&conn);
        let scan = crate::domain::identity::scan_exception_slots(&conn, chrono_tz::UTC).unwrap();
        assert_eq!(scan.duplicates.len(), 1);
        assert_eq!(scan.duplicates[0].keep, "dupA");
        assert_eq!(scan.duplicates[0].extra, vec!["dupB".to_string()]);
        assert_eq!(scan.invalid.iter().map(|i| i.row_id.as_str()).collect::<Vec<_>>(), ["bad"]);
        assert_eq!(lesson_count(&conn), 5);
    }

    #[test]
    fn instance_dedupe_archives_extra_rows_of_that_slot_only() {
        let conn = test_conn();
        slot_fixture(&conn);
        let keep = dedupe_exceptions_for_instance(&conn, "p1", "2026-11-09T10:00:00.000Z").unwrap();
        assert_eq!(keep.as_deref(), Some("dupA"));
        let ids: Vec<String> = conn
            .prepare("SELECT id FROM lessons ORDER BY id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(ids, ["bad", "dupA", "e16", "p1"]);
        let archived: String = conn
            .query_row("SELECT id FROM archived_lessons", [], |r| r.get(0))
            .unwrap();
        assert_eq!(archived, "dupB");
    }

    #[test]
    fn failed_cleanup_rolls_back_all_rows() {
        let conn = test_conn();
        slot_fixture(&conn);
        conn.execute_batch("DROP TABLE archived_reminders").unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(dedupe_exceptions_for_instance(&conn, "p1", "2026-11-09").is_err());
        conn.execute_batch("ROLLBACK").unwrap();
        assert_eq!(lesson_count(&conn), 5);
        let archives: i64 = conn.query_row("SELECT COUNT(*) FROM lesson_archive", [], |r| r.get(0)).unwrap();
        assert_eq!(archives, 0);
    }

    fn ids(conn: &Connection) -> Vec<String> {
        conn.prepare("SELECT id FROM lessons ORDER BY id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn dedupe_migration_archives_extras_once_and_is_restorable() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Ivan");
        slot_fixture(&conn);
        conn.execute("INSERT INTO lesson_students (lesson_id, student_id, cost, currency, payment_status) VALUES ('dupB', 's1', 50.0, 'USD', 'paid')", []).unwrap();

        assert_eq!(run_exception_dedupe_migration(&conn).unwrap(), 1);
        assert_eq!(ids(&conn), ["bad", "dupA", "e16", "p1"]);
        let fk: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 0);
        let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(integrity, "ok");

        // Idempotent: second run is a no-op even if a new duplicate appears.
        insert_lesson_ex(&conn, "dupC", "Ivan", "2026-11-16T10:00:00Z", "scheduled", None, Some("p1"), Some("2026-11-16T10:00:00Z"));
        assert_eq!(run_exception_dedupe_migration(&conn).unwrap(), 0);
        assert!(ids(&conn).contains(&"dupC".to_string()));

        // The archived row comes back with its participant and payment.
        let archive_id: String = conn.query_row("SELECT id FROM lesson_archive WHERE action = 'exception_dedupe'", [], |r| r.get(0)).unwrap();
        let pay: String = conn
            .query_row("SELECT payment_status FROM archived_lesson_students WHERE archive_id = ?1 AND lesson_id = 'dupB'", params![archive_id], |r| r.get(0))
            .unwrap();
        assert_eq!(pay, "paid");
    }

    #[test]
    fn dedupe_migration_failure_changes_nothing() {
        let conn = test_conn();
        slot_fixture(&conn);
        conn.execute_batch("DROP TABLE archived_reminders").unwrap();
        assert!(run_exception_dedupe_migration(&conn).is_err());
        assert_eq!(lesson_count(&conn), 5);
        assert!(!exception_dedupe_done(&conn));
        let archives: i64 = conn.query_row("SELECT COUNT(*) FROM lesson_archive", [], |r| r.get(0)).unwrap();
        assert_eq!(archives, 0);
    }

    #[test]
    fn expanded_keeps_singles_and_excludes_parents() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "single",
            "Maria",
            "2026-03-10T09:00:00Z",
            "scheduled",
            None,
            None,
            None,
        );
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        let out = expanded_lessons_in_range(
            &conn,
            "2026-03-09T00:00:00Z".parse().unwrap(),
            "2026-03-16T23:59:59Z".parse().unwrap(),
        )
        .unwrap();
        let ids: Vec<&str> = out.iter().map(|l| l.id.as_str()).collect();
        // The recurring parent row itself must never appear.
        assert!(!ids.contains(&"p1"));
        assert_eq!(
            ids,
            [
                "p1::2026-03-09T10:00:00.000Z",
                "single",
                "p1::2026-03-16T10:00:00.000Z"
            ]
        );
        // Sorted by start instant: Mar 9 10:00 < Mar 10 09:00 < Mar 16 10:00.
        assert_eq!(out[1].start_at, "2026-03-10T09:00:00Z");
    }

    #[test]
    fn find_overlaps_detects_regular_conflict() {
        let conn = test_conn();
        insert_lesson(&conn, "l1", "Ivan", "2026-03-10T10:00:00Z", 60, "scheduled");
        insert_lesson(&conn, "l2", "Maria", "2026-03-10T10:30:00Z", 60, "scheduled");
        let overlaps = find_overlaps(
            &conn,
            "2026-03-10T10:30:00Z".parse().unwrap(),
            60,
            Some("l2"),
        )
        .unwrap();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].id, "l1");
    }

    #[test]
    fn find_overlaps_excludes_self_and_cancelled() {
        let conn = test_conn();
        insert_lesson(&conn, "l1", "Ivan", "2026-03-10T10:00:00Z", 60, "scheduled");
        insert_lesson(&conn, "l2", "Maria", "2026-03-10T10:00:00Z", 60, "cancelled");
        let overlaps = find_overlaps(
            &conn,
            "2026-03-10T10:00:00Z".parse().unwrap(),
            60,
            Some("l1"),
        )
        .unwrap();
        assert!(overlaps.is_empty());
    }

    #[test]
    fn find_overlaps_detects_series_instance() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        let overlaps = find_overlaps(
            &conn,
            "2026-03-16T10:15:00Z".parse().unwrap(),
            60,
            None,
        )
        .unwrap();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].id, "p1::2026-03-16T10:00:00.000Z");
    }

    #[test]
    fn find_overlaps_excludes_instance_and_slot() {
        let conn = test_conn();
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T10:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        // Excluding the Mar 16 slot via `parent::ISO` removes only that instance.
        let overlaps = find_overlaps(
            &conn,
            "2026-03-16T10:15:00Z".parse().unwrap(),
            60,
            Some("p1::2026-03-16T10:00:00.000Z"),
        )
        .unwrap();
        assert!(overlaps.is_empty());
        // Another slot of the same series still overlaps.
        let overlaps = find_overlaps(
            &conn,
            "2026-03-23T10:15:00Z".parse().unwrap(),
            60,
            Some("p1::2026-03-16T10:00:00.000Z"),
        )
        .unwrap();
        assert_eq!(overlaps.len(), 1);
        // A cancelled exception suppresses its slot — no overlap there.
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-23T10:00:00Z",
            "cancelled",
            None,
            Some("p1"),
            Some("2026-03-23T10:00:00.000Z"),
        );
        let overlaps = find_overlaps(
            &conn,
            "2026-03-23T10:15:00Z".parse().unwrap(),
            60,
            None,
        )
        .unwrap();
        assert!(overlaps.is_empty());
    }

    #[test]
    fn exception_row_ids_and_find_overlaps_exclude_slot_rows() {
        let conn = test_conn();
        // Weekly series p1 at 18:00; exception row e1 materialized for the Mar 16 slot.
        insert_lesson_ex(
            &conn,
            "p1",
            "Ivan",
            "2026-03-09T18:00:00Z",
            "scheduled",
            Some("FREQ=WEEKLY"),
            None,
            None,
        );
        insert_lesson_ex(
            &conn,
            "e1",
            "Ivan",
            "2026-03-16T18:00:00Z",
            "scheduled",
            None,
            Some("p1"),
            Some("2026-03-16T18:00:00.000Z"),
        );
        let inst = "2026-03-16T18:00:00.000Z";
        let tz = crate::occurrences::timezone(&conn);
        let extra = exception_row_ids(&conn, "p1", inst, tz).unwrap();
        assert_eq!(extra, vec!["e1".to_string()]);
        // Moving that slot to 17:40: without extra exclusions the check still
        // reports e1's own row at 18:00 (the bug), with them it is clean.
        let start: DateTime<Utc> = "2026-03-16T17:40:00Z".parse().unwrap();
        let exclude = format!("p1::{inst}");
        let overlaps = find_overlaps(&conn, start, 60, Some(&exclude)).unwrap();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].id, "e1");
        let overlaps = find_overlaps_excluding_rows(&conn, start, 60, Some(&exclude), &extra)
            .unwrap();
        assert!(overlaps.is_empty());
    }

    #[test]
    fn display_name_resolves_via_students_and_falls_back() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Anna");
        // Linked lesson — stored name is a snapshot taken at write time.
        insert_lesson(&conn, "l1", "Anna", "2030-01-10T12:00:00Z", 60, "scheduled");
        conn.execute(
            "INSERT INTO lesson_students (lesson_id, student_id, payment_status)
             VALUES ('l1', 's1', 'unpaid')",
            [],
        )
        .unwrap();
        // Orphaned lesson — no lesson_students rows, stored name only.
        insert_lesson(&conn, "l2", "Ghost", "2030-01-10T14:00:00Z", 60, "scheduled");

        // Renaming the student updates every read path without touching lessons.
        conn.execute("UPDATE students SET name = 'Anya' WHERE id = 's1'", [])
            .unwrap();

        assert_eq!(load_lesson_by_id(&conn, "l1").unwrap().student_name, "Anya");
        assert_eq!(
            load_lesson_by_id(&conn, "l2").unwrap().student_name,
            "Ghost"
        );

        let occs = crate::occurrences::collect(
            &conn,
            chrono_tz::Europe::Moscow,
            chrono::NaiveDate::from_ymd_opt(2030, 1, 9).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2030, 1, 12).unwrap(),
        )
        .unwrap();
        let names: Vec<&str> = occs.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Anya", "Ghost"]);
    }

    /// Parity dump for `src/lib/parity.test.ts`: expands a real DB copy for the
    /// ranges in PARITY_IN and writes `{name, lessons:[{id,start}]}` to PARITY_OUT.
    /// `PARITY_DB=<copy> PARITY_IN=<json> PARITY_OUT=<json> cargo test -- --ignored`
    #[test]
    #[ignore]
    fn expanded_dump_real_db() {
        let db = std::env::var("PARITY_DB").expect("PARITY_DB");
        let input_path = std::env::var("PARITY_IN").expect("PARITY_IN");
        let out_path = std::env::var("PARITY_OUT").expect("PARITY_OUT");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();

        let input: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&input_path).unwrap()).unwrap();
        let mut dump = Vec::new();
        for range in input["ranges"].as_array().unwrap() {
            let from: DateTime<Utc> = range["from"].as_str().unwrap().parse().unwrap();
            let to: DateTime<Utc> = range["to"].as_str().unwrap().parse().unwrap();
            let lessons = expanded_lessons_in_range(&conn, from, to).unwrap();
            let items: Vec<serde_json::Value> = lessons
                .iter()
                .map(|l| serde_json::json!({"id": l.id, "start": l.start_at}))
                .collect();
            dump.push(serde_json::json!({
                "name": range["name"],
                "from": range["from"],
                "to": range["to"],
                "lessons": items,
            }));
        }
        std::fs::write(&out_path, serde_json::to_string_pretty(&dump).unwrap()).unwrap();
    }

    // --- reconcile_prepaid ---

    fn link_student(conn: &Connection, lesson_id: &str, student_id: &str, payment: &str, flag: bool) {
        conn.execute(
            "INSERT INTO lesson_students (lesson_id, student_id, cost, payment_status, paid_via_prepaid)
             VALUES (?1, ?2, 10.0, ?3, ?4)",
            params![lesson_id, student_id, payment, flag as i64],
        )
        .unwrap();
    }

    fn set_balance(conn: &Connection, student_id: &str, n: i64) {
        conn.execute(
            "UPDATE students SET paid_lessons = ?2 WHERE id = ?1",
            params![student_id, n],
        )
        .unwrap();
    }

    fn balance(conn: &Connection, student_id: &str) -> i64 {
        conn.query_row(
            "SELECT paid_lessons FROM students WHERE id = ?1",
            params![student_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn share_state(conn: &Connection, lesson_id: &str, student_id: &str) -> (String, bool) {
        conn.query_row(
            "SELECT payment_status, paid_via_prepaid FROM lesson_students WHERE lesson_id = ?1 AND student_id = ?2",
            params![lesson_id, student_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)),
        )
        .unwrap()
    }

    #[test]
    fn reconcile_consumes_prepaid_on_terminal_unpaid() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "unpaid", false);
        set_balance(&conn, "s1", 2);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (payment, flag) = share_state(&conn, "l1", "s1");
        assert_eq!(payment, "paid");
        assert!(flag);
        assert_eq!(balance(&conn, "s1"), 1);
        let lesson_payment: String = conn
            .query_row("SELECT payment_status FROM lessons WHERE id = 'l1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(lesson_payment, "paid");
    }

    #[test]
    fn reconcile_no_consume_without_balance() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "unpaid", false);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (payment, flag) = share_state(&conn, "l1", "s1");
        assert_eq!(payment, "unpaid");
        assert!(!flag);
    }

    #[test]
    fn reconcile_no_consume_on_manual_payment() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "paid", false);
        set_balance(&conn, "s1", 3);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (_, flag) = share_state(&conn, "l1", "s1");
        assert!(!flag);
        assert_eq!(balance(&conn, "s1"), 3);
    }

    #[test]
    fn reconcile_refunds_on_revert_to_scheduled() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "scheduled");
        link_student(&conn, "l1", "s1", "paid", true);
        set_balance(&conn, "s1", 1);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (payment, flag) = share_state(&conn, "l1", "s1");
        assert_eq!(payment, "unpaid");
        assert!(!flag);
        assert_eq!(balance(&conn, "s1"), 2);
    }

    #[test]
    fn reconcile_refunds_on_payment_strip() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "unpaid", true);
        set_balance(&conn, "s1", 0);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (_, flag) = share_state(&conn, "l1", "s1");
        assert!(!flag);
        assert_eq!(balance(&conn, "s1"), 1);
    }

    #[test]
    fn reconcile_stable_when_terminal_paid_flagged() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "no_show");
        link_student(&conn, "l1", "s1", "paid", true);
        set_balance(&conn, "s1", 2);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (payment, flag) = share_state(&conn, "l1", "s1");
        assert_eq!(payment, "paid");
        assert!(flag);
        assert_eq!(balance(&conn, "s1"), 2);
    }

    #[test]
    fn reconcile_refunds_removed_student() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_student(&conn, "s2", "Bob");
        insert_lesson(&conn, "l1", "Alice", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "paid", true);
        set_balance(&conn, "s1", 0);
        // s2 был удалён из занятия при правке — строки уже нет
        set_balance(&conn, "s2", 0);

        reconcile_prepaid(&conn, "l1", &["s2".to_string()]).unwrap();

        assert_eq!(balance(&conn, "s2"), 1);
        // s1 не тронут — стабильное состояние
        assert_eq!(balance(&conn, "s1"), 0);
    }

    #[test]
    fn reconcile_group_lesson_per_student() {
        let conn = test_conn();
        insert_student(&conn, "s1", "Alice");
        insert_student(&conn, "s2", "Bob");
        insert_lesson(&conn, "l1", "Alice, Bob", "2025-01-10T10:00:00Z", 60, "completed");
        link_student(&conn, "l1", "s1", "unpaid", false);
        link_student(&conn, "l1", "s2", "unpaid", false);
        set_balance(&conn, "s1", 1);

        reconcile_prepaid(&conn, "l1", &[]).unwrap();

        let (p1, f1) = share_state(&conn, "l1", "s1");
        let (p2, f2) = share_state(&conn, "l1", "s2");
        assert_eq!((p1.as_str(), f1), ("paid", true));
        assert_eq!((p2.as_str(), f2), ("unpaid", false));
        assert_eq!(balance(&conn, "s1"), 0);
        // Уровень занятия — unpaid, пока Bob не оплатил
        let lesson_payment: String = conn
            .query_row("SELECT payment_status FROM lessons WHERE id = 'l1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(lesson_payment, "unpaid");
    }
}

/// «Начать занятие»: фиксирует первый факт старта в `started_at` —
/// повторные открытия кабины отметку не двигают, поэтому «начать» один
/// и тот же урок сто раз не выйдет. Экземпляры серий материализуются
/// так же, как при отметках статусов.
#[tauri::command]
pub fn start_lesson(
    state: tauri::State<AppState>,
    lesson_id: String,
    instance_date: Option<String>,
) -> Result<(), String> {
    state.pool.with_conn(|conn| {
        let tz = crate::occurrences::timezone(conn);
        let occ_id = match lesson_id.split_once("::") {
            Some((parent, iso)) => {
                let raw = instance_date
                    .filter(|d| !d.is_empty())
                    .unwrap_or_else(|| iso.to_string());
                let dt = raw
                    .parse::<DateTime<Utc>>()
                    .or_else(|_| iso.parse::<DateTime<Utc>>())
                    .map_err(|e| e.to_string())?;
                let local = dt.with_timezone(&tz).date_naive();
                format!("{parent}@{}", local.format("%Y%m%d"))
            }
            None => lesson_id.clone(),
        };
        let row_id = crate::occurrences::materialize(conn, &occ_id, tz)?;
        conn.execute(
            "UPDATE lessons SET started_at = COALESCE(started_at, ?2) WHERE id = ?1",
            params![row_id, Utc::now().to_rfc3339()],
        )
        .map_err(|e| e.to_string())?;
        log_activity(conn, "lesson", "started", Some(&row_id), None, None, None, None, Some("app"));
        Ok(())
    })
}
