use crate::commands::lessons::log_activity;
use crate::db::AppState;
use crate::models::{Homework, HomeworkInput};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection, Row};
use uuid::Uuid;

const MAX_TEXT_LEN: usize = 2000;

const HW_SELECT: &str = "SELECT id, student_id, text, assigned_at, due_at, status, result, checked_at, lesson_key, delivered_at, done_at, created_at, updated_at FROM homework";

fn row_to_homework(row: &Row) -> Result<Homework, rusqlite::Error> {
    Ok(Homework {
        id: row.get(0)?,
        student_id: row.get(1)?,
        text: row.get(2)?,
        assigned_at: row.get(3)?,
        due_at: row.get(4)?,
        status: row.get(5)?,
        result: row.get(6)?,
        checked_at: row.get(7)?,
        lesson_key: row.get(8)?,
        delivered_at: row.get(9)?,
        done_at: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

fn validate(text: &str, due_at: Option<&str>) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Текст задания пустой".into());
    }
    if text.chars().count() > MAX_TEXT_LEN {
        return Err(format!("Текст задания длиннее {MAX_TEXT_LEN} символов"));
    }
    if let Some(d) = due_at {
        if NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err() {
            return Err("Срок должен быть датой ГГГГ-ММ-ДД".into());
        }
    }
    Ok(text.to_string())
}

fn get_homework(conn: &Connection, id: &str) -> Result<Homework, String> {
    conn.query_row(&format!("{HW_SELECT} WHERE id = ?1"), params![id], row_to_homework)
        .map_err(|_| "Домашнее задание не найдено".to_string())
}

pub(crate) fn insert_homework(conn: &Connection, input: &HomeworkInput) -> Result<Homework, String> {
    let text = validate(&input.text, input.due_at.as_deref())?;
    let student_name: String = conn
        .query_row("SELECT name FROM students WHERE id = ?1", params![input.student_id], |r| r.get(0))
        .map_err(|_| "Ученик не найден".to_string())?;
    let now = Utc::now().to_rfc3339();
    let id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO homework (id, student_id, text, assigned_at, due_at, status, lesson_key, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7, ?7)",
        params![id, input.student_id, text, now, input.due_at, input.lesson_key, now],
    )
    .map_err(|e| e.to_string())?;
    log_activity(
        conn, "homework", "homework_created",
        Some(&id), Some(&student_name),
        None, None, Some(&text), input.lesson_key.as_deref(),
    );
    get_homework(conn, &id)
}

pub(crate) fn update_homework(conn: &Connection, id: &str, text: &str, due_at: Option<&str>) -> Result<(), String> {
    let hw = get_homework(conn, id)?;
    if hw.status != "active" {
        return Err("Завершённое задание нельзя править".into());
    }
    let text = validate(text, due_at)?;
    conn.execute(
        "UPDATE homework SET text = ?1, due_at = ?2, updated_at = ?3 WHERE id = ?4",
        params![text, due_at, Utc::now().to_rfc3339(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn delete_homework(conn: &Connection, id: &str) -> Result<(), String> {
    let hw = get_homework(conn, id)?;
    if hw.status != "active" {
        return Err("Завершённое задание нельзя удалить".into());
    }
    conn.execute(
        "UPDATE homework SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![Utc::now().to_rfc3339(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn list_homework(conn: &Connection, student_id: &str) -> Result<Vec<Homework>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "{HW_SELECT} WHERE student_id = ?1 AND deleted_at IS NULL
             ORDER BY
               CASE WHEN status = 'active' THEN 0 ELSE 1 END,
               CASE WHEN status = 'active' AND due_at IS NULL THEN 1 ELSE 0 END,
               CASE WHEN status = 'active' THEN due_at ELSE '' END ASC,
               CASE WHEN status = 'closed' THEN checked_at ELSE '' END DESC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![student_id], row_to_homework)
        .map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

fn validate_due(d: &str) -> Result<(), String> {
    if NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err() {
        return Err("Срок должен быть датой ГГГГ-ММ-ДД".into());
    }
    Ok(())
}

/// Date of the student's nearest future occurrence in the tutor timezone,
/// `None` when nothing is scheduled within the lookahead window.
pub(crate) fn next_lesson_date_for_student(conn: &Connection, student_id: &str) -> Option<String> {
    let tz = crate::occurrences::timezone(conn);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let occs = crate::occurrences::collect(conn, tz, today, today + chrono::Duration::days(62)).ok()?;
    let mut stmt = conn
        .prepare("SELECT lesson_id FROM lesson_students WHERE student_id = ?1")
        .ok()?;
    let rows: std::collections::HashSet<String> = stmt
        .query_map(params![student_id], |r| r.get(0))
        .ok()?
        .filter_map(|r| r.ok())
        .collect();
    let now = Utc::now();
    occs.iter()
        .filter(|o| rows.contains(&o.row_id) && o.status != "cancelled" && o.start_utc > now)
        .map(|o| o.start_utc.with_timezone(&tz).format("%Y-%m-%d").to_string())
        .next()
}

fn due_fallback(conn: &Connection, student_id: &str) -> String {
    next_lesson_date_for_student(conn, student_id).unwrap_or_else(|| {
        let tz = crate::occurrences::timezone(conn);
        (Utc::now().with_timezone(&tz) + chrono::Duration::days(7))
            .format("%Y-%m-%d")
            .to_string()
    })
}

/// Active homework count for students having lessons on the given local day;
/// archived students are excluded. Feeds the morning digest line.
#[allow(dead_code)] // consumed by the morning digest line (homework-in-bot task)
pub(crate) fn homework_active_count_for_day(conn: &Connection, date: NaiveDate) -> i64 {
    let tz = crate::occurrences::timezone(conn);
    let Ok(occs) = crate::occurrences::collect(conn, tz, date, date) else {
        return 0;
    };
    let row_ids: std::collections::HashSet<&str> = occs.iter().map(|o| o.row_id.as_str()).collect();
    if row_ids.is_empty() {
        return 0;
    }
    let placeholders = row_ids.iter().enumerate().map(|(i, _)| format!("?{}", i + 1)).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT COUNT(*) FROM homework h
         WHERE h.deleted_at IS NULL AND h.status = 'active' AND h.student_id IN (
             SELECT DISTINCT ls.student_id FROM lesson_students ls
             JOIN students st ON st.id = ls.student_id AND st.archived = 0
             WHERE ls.lesson_id IN ({placeholders})
         )"
    );
    let params_vec: Vec<&dyn rusqlite::ToSql> = row_ids.iter().map(|r| r as &dyn rusqlite::ToSql).collect();
    conn.query_row(&sql, params_vec.as_slice(), |r| r.get(0)).unwrap_or(0)
}

pub(crate) fn check_homework(
    conn: &Connection,
    id: &str,
    result: &str,
    decision: &str,
    due_at: Option<&str>,
) -> Result<Homework, String> {
    if !["not_done", "partial", "with_errors", "done"].contains(&result) {
        return Err("Неизвестная оценка".into());
    }
    if !["carry", "close"].contains(&decision) {
        return Err("Неизвестное решение".into());
    }
    let hw = get_homework(conn, id)?;
    if hw.status != "active" {
        return Err("Задание уже завершено".into());
    }
    if let Some(d) = due_at {
        validate_due(d)?;
    }
    let new_due = if decision == "carry" {
        Some(match due_at {
            Some(d) => d.to_string(),
            None => due_fallback(conn, &hw.student_id),
        })
    } else {
        hw.due_at.clone()
    };
    let status = if decision == "close" { "closed" } else { "active" };
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE homework SET result = ?1, checked_at = ?2, status = ?3, due_at = ?4, updated_at = ?2 WHERE id = ?5",
        params![result, now, status, new_due, id],
    )
    .map_err(|e| e.to_string())?;
    let student_name: String = conn
        .query_row("SELECT name FROM students WHERE id = ?1", params![hw.student_id], |r| r.get(0))
        .unwrap_or_default();
    log_activity(
        conn, "homework", "homework_checked",
        Some(id), Some(&student_name),
        None, None, Some(result), Some(decision),
    );
    get_homework(conn, id)
}

#[tauri::command]
pub fn homework_check(
    state: tauri::State<AppState>,
    id: String,
    result: String,
    decision: String,
    due_at: Option<String>,
) -> Result<Homework, String> {
    state.pool.with_conn(|conn| check_homework(conn, &id, &result, &decision, due_at.as_deref()))
}

#[tauri::command]
pub fn homework_due_suggestion_cmd(state: tauri::State<AppState>, student_id: String) -> Result<String, String> {
    state.pool.with_conn(|conn| Ok(due_fallback(conn, &student_id)))
}

#[tauri::command]
pub fn homework_create(state: tauri::State<AppState>, input: HomeworkInput) -> Result<Homework, String> {
    state.pool.with_conn(|conn| insert_homework(conn, &input))
}

#[tauri::command]
pub fn homework_update(state: tauri::State<AppState>, id: String, text: String, due_at: Option<String>) -> Result<(), String> {
    state.pool.with_conn(|conn| update_homework(conn, &id, &text, due_at.as_deref()))
}

#[tauri::command]
pub fn homework_delete(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| delete_homework(conn, &id))
}

#[tauri::command]
pub fn homework_list(state: tauri::State<AppState>, student_id: String) -> Result<Vec<Homework>, String> {
    state.pool.with_conn(|conn| list_homework(conn, &student_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations;
    use chrono::NaiveDate;
    use rusqlite::Connection;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrations::run(&conn).unwrap();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO students (id, name, created_at, updated_at) VALUES ('s1', 'Иван', ?1, ?1)",
            params![now],
        )
        .unwrap();
        conn
    }

    #[test]
    fn homework_crud_roundtrip() {
        let conn = setup();
        let input = HomeworkInput {
            student_id: "s1".into(),
            text: "стр. 5 упр. 1–10, перевести текст".into(),
            due_at: Some("2026-01-20".into()),
            lesson_key: None,
        };
        let hw = insert_homework(&conn, &input).unwrap();
        assert_eq!(hw.status, "active");
        assert_eq!(hw.result, None);
        assert_eq!(hw.due_at.as_deref(), Some("2026-01-20"));

        let list = list_homework(&conn, "s1").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].text, "стр. 5 упр. 1–10, перевести текст");

        update_homework(&conn, &hw.id, "добавить слова", Some("2026-01-22")).unwrap();
        let list = list_homework(&conn, "s1").unwrap();
        assert_eq!(list[0].text, "добавить слова");
        assert_eq!(list[0].due_at.as_deref(), Some("2026-01-22"));

        delete_homework(&conn, &hw.id).unwrap();
        assert!(list_homework(&conn, "s1").unwrap().is_empty());
    }

    #[test]
    fn homework_validation() {
        let conn = setup();
        let empty = HomeworkInput {
            student_id: "s1".into(),
            text: "   ".into(),
            due_at: None,
            lesson_key: None,
        };
        assert!(insert_homework(&conn, &empty).is_err());
        let too_long = HomeworkInput {
            student_id: "s1".into(),
            text: "x".repeat(2001),
            due_at: None,
            lesson_key: None,
        };
        assert!(insert_homework(&conn, &too_long).is_err());
        let bad_date = HomeworkInput {
            student_id: "s1".into(),
            text: "ok".into(),
            due_at: Some("не дата".into()),
            lesson_key: None,
        };
        assert!(insert_homework(&conn, &bad_date).is_err());
    }

    #[test]
    fn homework_create_logged() {
        let conn = setup();
        let input = HomeworkInput {
            student_id: "s1".into(),
            text: "упражнение".into(),
            due_at: None,
            lesson_key: None,
        };
        insert_homework(&conn, &input).unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM activity_log WHERE action = 'homework_created'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn homework_list_ordering() {
        let conn = setup();
        for (text, due) in [
            ("без срока", None),
            ("поздняя", Some("2026-02-01")),
            ("ранняя", Some("2026-01-15")),
        ] {
            insert_homework(
                &conn,
                &HomeworkInput {
                    student_id: "s1".into(),
                    text: text.into(),
                    due_at: due.map(String::from),
                    lesson_key: None,
                },
            )
            .unwrap();
        }
        let list = list_homework(&conn, "s1").unwrap();
        assert_eq!(list[0].text, "ранняя");
        assert_eq!(list[1].text, "поздняя");
        assert_eq!(list[2].text, "без срока");
    }
    fn insert_series(conn: &Connection, id: &str, start_utc: &str, rule: Option<&str>) {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, status, payment_status, recurrence_rule, created_at, updated_at)
             VALUES (?1, 'Иван', 'Math', ?2, 60, 'scheduled', 'unpaid', ?3, ?4, ?4)",
            params![id, start_utc, rule, now],
        )
        .unwrap();
    }

    fn insert_single(conn: &Connection, id: &str, start_utc: &str) {
        insert_series(conn, id, start_utc, None);
    }

    fn link_student(conn: &Connection, lesson_id: &str, student_id: &str) {
        conn.execute(
            "INSERT INTO lesson_students (lesson_id, student_id, cost, currency, payment_status) VALUES (?1, ?2, 10, 'USD', 'unpaid')",
            params![lesson_id, student_id],
        )
        .unwrap();
    }

    fn make_hw(conn: &Connection, student: &str) -> Homework {
        insert_homework(conn, &HomeworkInput {
            student_id: student.into(),
            text: "задание".into(),
            due_at: None,
            lesson_key: None,
        })
        .unwrap()
    }

    #[test]
    fn check_close_finalizes() {
        let conn = setup();
        let hw = make_hw(&conn, "s1");
        let checked = check_homework(&conn, &hw.id, "done", "close", None).unwrap();
        assert_eq!(checked.status, "closed");
        assert_eq!(checked.result.as_deref(), Some("done"));
        assert!(checked.checked_at.is_some());
        assert!(check_homework(&conn, &hw.id, "done", "close", None).is_err());
    }

    #[test]
    fn check_carry_keeps_active() {
        let conn = setup();
        let hw = make_hw(&conn, "s1");
        let carried = check_homework(&conn, &hw.id, "partial", "carry", Some("2026-03-01")).unwrap();
        assert_eq!(carried.status, "active");
        assert_eq!(carried.result.as_deref(), Some("partial"));
        assert_eq!(carried.due_at.as_deref(), Some("2026-03-01"));
        let rechecked = check_homework(&conn, &hw.id, "done", "carry", Some("2026-03-08")).unwrap();
        assert_eq!(rechecked.result.as_deref(), Some("done"));
        assert_eq!(rechecked.due_at.as_deref(), Some("2026-03-08"));
    }

    #[test]
    fn carry_default_due_uses_next_lesson() {
        let conn = setup();
        insert_series(&conn, "l1", "2027-01-11T15:00:00.000Z", Some("FREQ=WEEKLY"));
        link_student(&conn, "l1", "s1");
        let hw = make_hw(&conn, "s1");
        let carried = check_homework(&conn, &hw.id, "not_done", "carry", None).unwrap();
        assert_eq!(carried.due_at.as_deref(), Some("2027-01-11"));
    }

    #[test]
    fn carry_without_lessons_adds_seven_days() {
        let conn = setup();
        let hw = make_hw(&conn, "s1");
        let carried = check_homework(&conn, &hw.id, "not_done", "carry", None).unwrap();
        let week = (Utc::now().with_timezone(&chrono_tz::Europe::Moscow) + chrono::Duration::days(7))
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(carried.due_at.as_deref(), Some(week.as_str()));
    }

    #[test]
    fn check_journal_written() {
        let conn = setup();
        let hw = make_hw(&conn, "s1");
        check_homework(&conn, &hw.id, "with_errors", "close", None).unwrap();
        let (nv, det): (String, String) = conn
            .query_row(
                "SELECT new_value, details FROM activity_log WHERE action = 'homework_checked'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(nv, "with_errors");
        assert_eq!(det, "close");
    }

    #[test]
    fn check_rejects_bad_values() {
        let conn = setup();
        let hw = make_hw(&conn, "s1");
        assert!(check_homework(&conn, &hw.id, "super", "close", None).is_err());
        assert!(check_homework(&conn, &hw.id, "done", "maybe", None).is_err());
    }

    #[test]
    fn active_count_skips_archived() {
        let conn = setup();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO students (id, name, archived, created_at, updated_at) VALUES ('s2', 'Мария', 1, ?1, ?1)",
            params![now],
        )
        .unwrap();
        insert_single(&conn, "l1", "2027-01-11T15:00:00.000Z");
        insert_single(&conn, "l2", "2027-01-11T17:00:00.000Z");
        link_student(&conn, "l1", "s1");
        link_student(&conn, "l2", "s2");
        make_hw(&conn, "s1");
        make_hw(&conn, "s2");
        let date = NaiveDate::parse_from_str("2027-01-11", "%Y-%m-%d").unwrap();
        assert_eq!(homework_active_count_for_day(&conn, date), 1);
    }

    #[test]
    fn due_suggestion_finds_next_lesson() {
        let conn = setup();
        insert_series(&conn, "l1", "2027-01-13T15:00:00.000Z", Some("FREQ=WEEKLY"));
        link_student(&conn, "l1", "s1");
        assert_eq!(
            next_lesson_date_for_student(&conn, "s1"),
            Some("2027-01-13".to_string())
        );
    }

    #[test]
    fn due_suggestion_none_without_lessons() {
        let conn = setup();
        assert_eq!(next_lesson_date_for_student(&conn, "s1"), None);
    }

}
