//! Lesson reviews: one personal review per (lesson row, local date, student).
//! Content is mood (fixed scale) + quick phrase + free text — at least one
//! of the three must be present, otherwise the review does not exist.
//! No lifecycle: always editable, soft-deletable, no change journal.

use crate::db::AppState;
use crate::models::{LessonReview, ReviewInput};
use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection, Row};
use uuid::Uuid;

const MAX_TEXT_LEN: usize = 2000;
const MAX_PHRASE_LEN: usize = 100;
const MOODS: [&str; 8] = ["fire", "great", "good", "ok", "tired", "hard", "down", "storm"];
const VISIBILITIES: [&str; 4] = ["private", "student", "parent", "all"];

const REVIEW_SELECT: &str = "SELECT id, lesson_id, lesson_date, student_id, mood, phrase, text, visible_to_student, visibility, created_at, updated_at FROM lesson_reviews";

fn row_to_review(row: &Row) -> Result<LessonReview, rusqlite::Error> {
    Ok(LessonReview {
        id: row.get(0)?,
        lesson_id: row.get(1)?,
        lesson_date: row.get(2)?,
        student_id: row.get(3)?,
        mood: row.get(4)?,
        phrase: row.get(5)?,
        text: row.get(6)?,
        visible_to_student: row.get::<_, i64>(7)? != 0,
        visibility: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

struct Clean {
    mood: Option<String>,
    phrase: Option<String>,
    text: Option<String>,
    visibility: String,
}

/// Унаследованная колонка остаётся для старых клиентов: виден ученику,
/// когда аудитория включает его.
fn legacy_visible(visibility: &str) -> bool {
    matches!(visibility, "student" | "all")
}

fn validate(input: &ReviewInput) -> Result<Clean, String> {
    if NaiveDate::parse_from_str(&input.lesson_date, "%Y-%m-%d").is_err() {
        return Err("Дата занятия должна быть ГГГГ-ММ-ДД".into());
    }
    let mood = match input.mood.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(m) if MOODS.contains(&m) => Some(m.to_string()),
        Some(_) => return Err("Неизвестное настроение".into()),
    };
    let phrase = match input.phrase.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(p) if p.chars().count() > MAX_PHRASE_LEN => return Err(format!("Фраза длиннее {MAX_PHRASE_LEN} символов")),
        Some(p) => Some(p.to_string()),
    };
    let text = match input.text.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(t) if t.chars().count() > MAX_TEXT_LEN => return Err(format!("Текст отзыва длиннее {MAX_TEXT_LEN} символов")),
        Some(t) => Some(t.to_string()),
    };
    if mood.is_none() && phrase.is_none() && text.is_none() {
        return Err("Пустой отзыв: заполните настроение, фразу или текст".into());
    }
    let visibility = match input.visibility.as_deref().map(str::trim) {
        None | Some("") => "all".to_string(),
        Some(v) if VISIBILITIES.contains(&v) => v.to_string(),
        Some(_) => return Err("Неизвестная видимость отзыва".into()),
    };
    Ok(Clean {
        mood,
        phrase,
        text,
        visibility,
    })
}

fn get_review(conn: &Connection, id: &str) -> Result<LessonReview, String> {
    conn.query_row(&format!("{REVIEW_SELECT} WHERE id = ?1 AND deleted_at IS NULL"), params![id], row_to_review)
        .map_err(|_| "Отзыв не найден".to_string())
}

/// Insert or update the one review of (lesson, date, student): the UNIQUE
/// triple decides — same triple is always an edit, never a duplicate.
pub(crate) fn upsert_review(conn: &Connection, input: &ReviewInput) -> Result<LessonReview, String> {
    let clean = validate(input)?;
    conn.query_row("SELECT id FROM students WHERE id = ?1", params![input.student_id], |r| r.get::<_, String>(0))
        .map_err(|_| "Ученик не найден".to_string())?;
    let now = Utc::now().to_rfc3339();
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM lesson_reviews WHERE lesson_id = ?1 AND lesson_date = ?2 AND student_id = ?3 AND deleted_at IS NULL",
            params![input.lesson_id, input.lesson_date, input.student_id],
            |r| r.get(0),
        )
        .ok();
    let id = match existing {
        Some(id) => {
            conn.execute(
                "UPDATE lesson_reviews SET mood = ?1, phrase = ?2, text = ?3, visible_to_student = ?4, visibility = ?5, updated_at = ?6 WHERE id = ?7",
                params![
                    clean.mood,
                    clean.phrase,
                    clean.text,
                    legacy_visible(&clean.visibility) as i64,
                    clean.visibility,
                    now,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
            id
        }
        None => {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO lesson_reviews (id, lesson_id, lesson_date, student_id, mood, phrase, text, visible_to_student, visibility, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                params![
                    id,
                    input.lesson_id,
                    input.lesson_date,
                    input.student_id,
                    clean.mood,
                    clean.phrase,
                    clean.text,
                    legacy_visible(&clean.visibility) as i64,
                    clean.visibility,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
            id
        }
    };
    get_review(conn, &id)
}

pub(crate) fn delete_review(conn: &Connection, id: &str) -> Result<(), String> {
    get_review(conn, id)?;
    conn.execute(
        "UPDATE lesson_reviews SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![Utc::now().to_rfc3339(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Легаси-переключатель (булев): виден/скрыт ↔ all/private. Держит обе
/// колонки согласованными; тонкие состояния ставит upsert через visibility.
pub(crate) fn set_review_visibility(conn: &Connection, id: &str, visible: bool) -> Result<(), String> {
    get_review(conn, id)?;
    conn.execute(
        "UPDATE lesson_reviews SET visible_to_student = ?1, visibility = ?2, updated_at = ?3 WHERE id = ?4",
        params![visible as i64, if visible { "all" } else { "private" }, Utc::now().to_rfc3339(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Newest lesson first — the student-card feed order.
pub(crate) fn list_reviews(conn: &Connection, student_id: &str) -> Result<Vec<LessonReview>, String> {
    let mut stmt = conn
        .prepare(&format!("{REVIEW_SELECT} WHERE student_id = ?1 AND deleted_at IS NULL ORDER BY lesson_date DESC, created_at DESC"))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![student_id], row_to_review).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub(crate) fn reviews_for_lesson(conn: &Connection, lesson_id: &str, lesson_date: &str) -> Result<Vec<LessonReview>, String> {
    let mut stmt = conn
        .prepare(&format!("{REVIEW_SELECT} WHERE lesson_id = ?1 AND lesson_date = ?2 AND deleted_at IS NULL"))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map(params![lesson_id, lesson_date], row_to_review).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ---------- tauri commands ----------

#[tauri::command]
pub fn review_upsert(state: tauri::State<AppState>, input: ReviewInput) -> Result<LessonReview, String> {
    state.pool.with_conn(|conn| upsert_review(conn, &input))
}

#[tauri::command]
pub fn review_delete(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| delete_review(conn, &id))
}

#[tauri::command]
pub fn review_set_visibility(state: tauri::State<AppState>, id: String, visible: bool) -> Result<(), String> {
    state.pool.with_conn(|conn| set_review_visibility(conn, &id, visible))
}

#[tauri::command]
pub fn review_list(state: tauri::State<AppState>, student_id: String) -> Result<Vec<LessonReview>, String> {
    state.pool.with_conn(|conn| list_reviews(conn, &student_id))
}

#[tauri::command]
pub fn review_for_lesson(state: tauri::State<AppState>, lesson_id: String, lesson_date: String) -> Result<Vec<LessonReview>, String> {
    state.pool.with_conn(|conn| reviews_for_lesson(conn, &lesson_id, &lesson_date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations;

    fn mem_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrations::run(&conn).unwrap();
        conn.execute(
            "INSERT INTO students (id, name, notes, created_at, updated_at) VALUES ('s1', 'Иван', '', '2024-01-01', '2024-01-01')",
            [],
        )
        .unwrap();
        conn
    }

    fn input() -> ReviewInput {
        ReviewInput {
            lesson_id: "l1".into(),
            lesson_date: "2026-12-23".into(),
            student_id: "s1".into(),
            mood: Some("fire".into()),
            phrase: None,
            text: None,
            visibility: None,
        }
    }

    #[test]
    fn upsert_creates_and_edits_same_triple() {
        let conn = mem_db();
        let r = upsert_review(&conn, &input()).unwrap();
        assert_eq!(r.mood.as_deref(), Some("fire"));
        assert!(r.visible_to_student);

        let mut second = input();
        second.mood = None;
        second.text = Some("винительный хромает".into());
        let r2 = upsert_review(&conn, &second).unwrap();
        assert_eq!(r2.id, r.id, "same triple — same row, not a duplicate");
        assert_eq!(r2.mood, None);
        assert_eq!(r2.text.as_deref(), Some("винительный хромает"));
        assert_eq!(list_reviews(&conn, "s1").unwrap().len(), 1);
    }

    #[test]
    fn empty_review_is_rejected() {
        let conn = mem_db();
        let mut empty = input();
        empty.mood = None;
        assert!(upsert_review(&conn, &empty).is_err());
        let mut blank = input();
        blank.mood = None;
        blank.text = Some("   ".into());
        assert!(upsert_review(&conn, &blank).is_err());
    }

    #[test]
    fn validation_mood_length_date() {
        let conn = mem_db();
        let mut bad = input();
        bad.mood = Some("ecstatic".into());
        assert!(upsert_review(&conn, &bad).is_err());

        let mut long = input();
        long.text = Some("а".repeat(2001));
        assert!(upsert_review(&conn, &long).is_err());
        long.text = Some("а".repeat(2000));
        assert!(upsert_review(&conn, &long).is_ok());

        let mut baddate = input();
        baddate.lesson_date = "23.12.2026".into();
        assert!(upsert_review(&conn, &baddate).is_err());
    }

    #[test]
    fn soft_delete_hides_everywhere() {
        let conn = mem_db();
        let r = upsert_review(&conn, &input()).unwrap();
        delete_review(&conn, &r.id).unwrap();
        assert!(list_reviews(&conn, "s1").unwrap().is_empty());
        assert!(reviews_for_lesson(&conn, "l1", "2026-12-23").unwrap().is_empty());
        // after deletion the triple is free again — a fresh insert, no conflict
        let r2 = upsert_review(&conn, &input()).unwrap();
        assert_ne!(r2.id, r.id);
    }

    #[test]
    fn visibility_toggle() {
        let conn = mem_db();
        let r = upsert_review(&conn, &input()).unwrap();
        set_review_visibility(&conn, &r.id, false).unwrap();
        assert!(!get_review(&conn, &r.id).unwrap().visible_to_student);
    }

    #[test]
    fn visibility_four_states() {
        let conn = mem_db();
        for (v, legacy_flag) in [
            ("private", false),
            ("student", true),
            ("parent", false),
            ("all", true),
        ] {
            let mut i = input();
            i.visibility = Some(v.into());
            let r = upsert_review(&conn, &i).unwrap();
            assert_eq!(r.visibility, v);
            assert_eq!(
                r.visible_to_student, legacy_flag,
                "legacy column derives from visibility"
            );
        }
        let mut bad = input();
        bad.visibility = Some("cousin".into());
        assert!(upsert_review(&conn, &bad).is_err());
        // нет значения — дефолт «всем», как прежний visible_to_student=1
        let i2 = input();
        assert_eq!(upsert_review(&conn, &i2).unwrap().visibility, "all");
    }

    #[test]
    fn moods_extended_scale() {
        let conn = mem_db();
        for m in ["fire", "great", "good", "ok", "tired", "hard", "down", "storm"] {
            let mut i = input();
            i.mood = Some(m.into());
            assert!(upsert_review(&conn, &i).is_ok(), "mood {m} must pass");
        }
        let mut bad = input();
        bad.mood = Some("ecstatic".into());
        assert!(upsert_review(&conn, &bad).is_err());
    }

    #[test]
    fn lesson_scoped_listing() {
        let conn = mem_db();
        upsert_review(&conn, &input()).unwrap();
        let mut other = input();
        other.lesson_date = "2026-12-16".into();
        upsert_review(&conn, &other).unwrap();
        assert_eq!(reviews_for_lesson(&conn, "l1", "2026-12-23").unwrap().len(), 1);
        assert_eq!(list_reviews(&conn, "s1").unwrap().len(), 2);
        // newest first in the feed
        assert_eq!(list_reviews(&conn, "s1").unwrap()[0].lesson_date, "2026-12-23");
    }
}
