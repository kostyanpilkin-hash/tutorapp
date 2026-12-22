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
}
