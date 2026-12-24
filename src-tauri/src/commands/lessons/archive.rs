use crate::db::AppState;
use crate::domain::identity::{exception_rank, parse_slot_key};
use chrono::Utc;
use rusqlite::{params, Connection};
use super::*;

/// Resolves the exception row for one slot inside the caller's transaction.
/// Extra rows of the same slot are archived (undoable) before removal; rows
/// with an unparseable instance key never match and are never deleted.
pub(crate) fn dedupe_exceptions_for_instance(
    conn: &Connection,
    parent_id: &str,
    instance_date: &str,
) -> Result<Option<String>, String> {
    let tz = crate::occurrences::timezone(conn);
    let target = parse_slot_key(parent_id, instance_date, tz).map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, recurrence_instance_date, status,
                    COALESCE(updated_at, ''), COALESCE(created_at, '')
             FROM lessons
             WHERE recurrence_parent_id = ?1
               AND recurrence_instance_date IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![parent_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;

    let mut matches: Vec<(String, String, String, String)> = Vec::new();
    for row in rows {
        let (id, inst, status, updated, created) = row.map_err(|e| e.to_string())?;
        if parse_slot_key(parent_id, &inst, tz).as_ref() == Ok(&target) {
            matches.push((id, status, updated, created));
        }
    }
    if matches.is_empty() {
        return Ok(None);
    }
    matches.sort_by(|a, b| exception_rank(&b.1, &b.2, &b.3, &b.0).cmp(&exception_rank(&a.1, &a.2, &a.3, &a.0)));
    let keep = matches[0].0.clone();
    let extra: Vec<String> = matches.into_iter().skip(1).map(|m| m.0).collect();
    if !extra.is_empty() {
        archive_rows(conn, "exception_dedupe", &extra)?;
        for id in &extra {
            delete_lesson_cascade(conn, id)?;
        }
    }
    Ok(Some(keep))
}

const DEDUPE_MIGRATION_KEY: &str = "migration_exception_slot_dedupe_v1";

/// One-time cleanup of duplicate exception rows (same parent + local date).
/// Only the rows `identity::scan_exception_slots` marks as `extra` are
/// touched: archived first (restorable via `restore_lesson_archive`), then
/// deleted, all in one transaction together with the done-flag. Invalid keys
/// are never touched. The caller must take a verified snapshot first.
/// Returns the number of archived rows.
pub(crate) fn exception_dedupe_done(conn: &Connection) -> bool {
    conn.query_row("SELECT 1 FROM settings WHERE key = ?1", params![DEDUPE_MIGRATION_KEY], |_| Ok(()))
        .is_ok()
}

/// Тело разовой миграции чистки дублей — без своей транзакции, чтобы вызываться
/// внутри чужой (в т.ч. с подавленным журналом синхронизации).
pub(crate) fn exception_dedupe_body(conn: &Connection) -> Result<usize, String> {
    if exception_dedupe_done(conn) {
        return Ok(0);
    }
    (|| -> Result<usize, String> {
        let tz = crate::occurrences::timezone(conn);
        let extra: Vec<String> = crate::domain::identity::scan_exception_slots(conn, tz)?
            .duplicates
            .into_iter()
            .flat_map(|g| g.extra)
            .collect();
        if !extra.is_empty() {
            let archive_id = archive_rows(conn, "exception_dedupe", &extra)?;
            for id in &extra {
                delete_lesson_cascade(conn, id)?;
            }
            if !crate::domain::identity::scan_exception_slots(conn, tz)?.duplicates.is_empty() {
                return Err("duplicates remain after cleanup".into());
            }
            log_activity(conn, "lesson", "exception_dedupe", None, None, None, None, Some(&extra.len().to_string()), Some(&archive_id));
        }
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            params![DEDUPE_MIGRATION_KEY, Utc::now().to_rfc3339()],
        )
        .map_err(|e| e.to_string())?;
        Ok(extra.len())
    })()
}

/// Разовая миграция чистки дублей — служебная запись: журнал синхронизации
/// подавлен, каждое устройство чистит свою копию само и сходится без обмена.
pub(crate) fn run_exception_dedupe_migration(conn: &Connection) -> Result<usize, String> {
    if exception_dedupe_done(conn) {
        return Ok(0);
    }
    crate::sync_control::with_sync_suppressed(conn, exception_dedupe_body)
}

pub(crate) fn archive_rows(
    conn: &Connection,
    action: &str,
    lesson_ids: &[String],
) -> Result<String, String> {
    if lesson_ids.is_empty() {
        return Ok(String::new());
    }
    let archive_id = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO lesson_archive (id, action, created_at) VALUES (?1, ?2, ?3)",
        params![archive_id, action, Utc::now().to_rfc3339()],
    )
    .map_err(|e| e.to_string())?;
    for id in lesson_ids {
        conn.execute(
            &format!(
                "INSERT INTO archived_lessons (archive_id, {LESSON_COLS}) SELECT ?1, {LESSON_COLS} FROM lessons WHERE id = ?2"
            ),
            params![archive_id, id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO archived_lesson_students (archive_id, lesson_id, student_id, cost, currency, payment_status)
             SELECT ?1, lesson_id, student_id, cost, currency, payment_status FROM lesson_students WHERE lesson_id = ?2",
            params![archive_id, id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO archived_reminders (archive_id, id, lesson_id, minutes_before)
             SELECT ?1, id, lesson_id, minutes_before FROM reminders WHERE lesson_id = ?2",
            params![archive_id, id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(archive_id)
}

/// Deletes "this and following": truncates the series before the instance
/// and removes future exceptions. Past history is preserved.
/// Returns archive id for undo.
#[tauri::command]
pub fn delete_lesson_series_from_instance(
    state: tauri::State<AppState>,
    id: String,
    instance_date: String,
) -> Result<String, String> {
    state.pool.with_conn(|conn| {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
        let result = (|| -> Result<String, String> {
            // Resolve parent id
            let parent_id: String = conn
                .query_row(
                    "SELECT COALESCE(NULLIF(recurrence_parent_id, ''), id) FROM lessons WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;

            let rule: Option<String> = conn
                .query_row(
                    "SELECT recurrence_rule FROM lessons WHERE id = ?1",
                    params![parent_id],
                    |r| r.get(0),
                )
                .ok()
                .flatten();

            // Collect exception rows at/after instance_date
            let mut estmt = conn
                .prepare("SELECT id FROM lessons WHERE recurrence_parent_id = ?1 AND recurrence_instance_date >= ?2")
                .map_err(|e| e.to_string())?;
            let exception_ids: Vec<String> = estmt
                .query_map(params![parent_id, instance_date], |row| row.get(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();

            // Archive everything we touch: parent (rule change) + exceptions
            let mut ids = vec![parent_id.clone()];
            ids.extend(exception_ids.clone());
            let archive_id = archive_rows(conn, "series_delete_from_instance", &ids)?;
            let pname: Option<String> = conn
                .query_row(
                    "SELECT student_name FROM lessons WHERE id = ?1",
                    params![parent_id],
                    |r| r.get(0),
                )
                .ok()
                .map(|n: String| {
                    lesson_display_name(conn, &parent_id, &n).unwrap_or(n)
                });
            log_activity(
                conn,
                "lesson",
                "series_deleted_from",
                Some(&parent_id),
                pname.as_deref(),
                Some("start_at"),
                None,
                Some(&instance_date),
                Some(&archive_id),
            );

            // Truncate series: strip COUNT/UNTIL, set UNTIL = day before instance
            if let Some(rule) = rule {
                if !rule.is_empty() {
                    let base: Vec<&str> = rule
                        .split(';')
                        .filter(|p| {
                            let u = p.to_uppercase();
                            !u.starts_with("UNTIL=") && !u.starts_with("COUNT=")
                        })
                        .collect();
                    let until = chrono::DateTime::parse_from_rfc3339(&instance_date)
                        .map(|d| (d - chrono::Duration::days(1)).to_rfc3339())
                        .map_err(|e| e.to_string())?;
                    let new_rule = format!("{};UNTIL={}", base.join(";"), until);
                    conn.execute(
                        "UPDATE lessons SET recurrence_rule = ?2, updated_at = ?3 WHERE id = ?1",
                        params![parent_id, new_rule, Utc::now().to_rfc3339()],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }

            // Delete future exceptions
            for eid in &exception_ids {
                conn.execute("DELETE FROM lessons WHERE id = ?1", params![eid])
                    .map_err(|e| e.to_string())?;
            }
            Ok(archive_id)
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
    })
}

/// Upsert восстановления (Д3): INSERT OR REPLACE запрещён для синхронизируемых
/// таблиц — он молча удаляет строку и сбрасывает версию. Конфликтная ветка
/// upsert-а идёт через UPDATE и штатно инкрементируется триггером.
/// Список SET строится из LESSON_COLS — руками не перечислять.
fn restore_upsert_sql() -> String {
    let set = LESSON_COLS
        .split(',')
        .map(str::trim)
        .filter(|c| *c != "id")
        .map(|c| format!("{c} = excluded.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "INSERT INTO lessons ({LESSON_COLS}) SELECT {LESSON_COLS} FROM archived_lessons          WHERE archive_id = ?1 ON CONFLICT(id) DO UPDATE SET {set}"
    )
}

pub(crate) fn restore_lesson_archive_tx(conn: &Connection, archive_id: &str) -> Result<(), String> {
    conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
            let restored: Option<(String, String)> = conn
                .query_row(
                    "SELECT id, student_name FROM archived_lessons WHERE archive_id = ?1 ORDER BY (recurrence_parent_id IS NULL OR recurrence_parent_id = '') DESC LIMIT 1",
                    params![archive_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            conn.execute(&restore_upsert_sql(), params![archive_id])
            .map_err(|e| e.to_string())?;
            if let Some((lid, lname)) = &restored {
                log_activity(conn, "lesson", "restored", Some(lid), Some(lname), None, None, None, None);
            }
            conn.execute(
                "INSERT OR IGNORE INTO lesson_students (lesson_id, student_id, cost, currency, payment_status)
                 SELECT lesson_id, student_id, cost, currency, payment_status FROM archived_lesson_students WHERE archive_id = ?1",
                params![archive_id],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "INSERT OR IGNORE INTO reminders (id, lesson_id, minutes_before)
                 SELECT id, lesson_id, minutes_before FROM archived_reminders WHERE archive_id = ?1",
                params![archive_id],
            )
            .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM archived_lessons WHERE archive_id = ?1", params![archive_id])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM archived_lesson_students WHERE archive_id = ?1", params![archive_id])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM archived_reminders WHERE archive_id = ?1", params![archive_id])
                .map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM lesson_archive WHERE id = ?1", params![archive_id])
                .map_err(|e| e.to_string())?;
            Ok(())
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
}

#[tauri::command]
pub fn restore_lesson_archive(
    state: tauri::State<AppState>,
    archive_id: String,
) -> Result<(), String> {
    state.pool.with_conn(|conn| restore_lesson_archive_tx(conn, &archive_id))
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

    #[test]
    fn restore_upsert_keeps_version() {
        let conn = test_conn();
        // Живое занятие, правленное дважды: версия 3.
        conn.execute_batch(
            "INSERT INTO lessons (id, student_name, start_at, created_at, updated_at)
             VALUES ('l1', 'Иван', '2026-12-24T10:00:00Z', '1', '1');
             UPDATE lessons SET student_name = 'Пётр' WHERE id = 'l1';
             UPDATE lessons SET student_name = 'Иван' WHERE id = 'l1';",
        )
        .unwrap();
        let v: i64 = conn.query_row("SELECT version FROM lessons WHERE id = 'l1'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 3);
        // Архивная копия того же занятия — живое при этом НЕ удалено (восстановление поверх).
        conn.execute_batch(
            "INSERT INTO lesson_archive (id, action, created_at) VALUES ('a1', 'test', '1');
             INSERT INTO archived_lessons (archive_id, id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at, materials, materials_link)
             SELECT 'a1', id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at, materials, materials_link
             FROM lessons WHERE id = 'l1';",
        )
        .unwrap();
        let before: i64 = conn.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap();
        restore_lesson_archive_tx(&conn, "a1").unwrap();
        let v: i64 = conn.query_row("SELECT version FROM lessons WHERE id = 'l1'", [], |r| r.get(0)).unwrap();
        assert!(v > 1, "восстановление поверх существующей строки не сбрасывает версию, version={v}");
        // В журнале — upsert восстановления и delete архивных строк.
        let mut st = conn.prepare("SELECT table_name, op FROM _outbox ORDER BY seq").unwrap();
        let rows: Vec<(String, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .skip(before as usize)
            .collect();
        assert!(
            rows.iter().any(|(t, op)| t == "lessons" && op == "upsert"),
            "восстановление журналируется upsert-ом: {rows:?}"
        );
        assert!(
            rows.iter().any(|(t, op)| t == "archived_lessons" && op == "delete"),
            "уборка архивных строк журналируется delete-ами: {rows:?}"
        );
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM archived_lessons WHERE archive_id = 'a1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "архивные строки убраны — поведение не изменилось");
    }
}
