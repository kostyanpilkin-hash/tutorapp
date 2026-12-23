//! Payment-reminder templates and review quick phrases.
//! Templates live in a table (they have flags: default/system); phrases are
//! a flat string list in a settings key — both shapes get covered by the T2
//! sync layer either way.
//!
//! Substitution contract: `{имя}`, `{сумма}`, `{занятия}` are replaced in the
//! template body. `render_template` substitutes raw — the HTML variant escapes
//! the values first, because bot messages are HTML and names are user data;
//! the template body itself is trusted (the tutor wrote it for their own bot).

use crate::db::AppState;
use crate::models::{PaymentTemplate, PaymentTemplateInput};
use chrono::Utc;
use rusqlite::{params, Connection, Row};
use uuid::Uuid;

const MAX_NAME_LEN: usize = 100;
const MAX_TEMPLATE_LEN: usize = 1000;
const MAX_PHRASES: usize = 50;
const MAX_PHRASE_LEN: usize = 100;

const T_SELECT: &str = "SELECT id, name, text, is_default, is_system, created_at, updated_at FROM payment_templates";

fn row_to_template(row: &Row) -> Result<PaymentTemplate, rusqlite::Error> {
    Ok(PaymentTemplate {
        id: row.get(0)?,
        name: row.get(1)?,
        text: row.get(2)?,
        is_default: row.get::<_, i64>(3)? != 0,
        is_system: row.get::<_, i64>(4)? != 0,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

/// Pure substitution — no escaping, see the module contract.
#[allow(dead_code)] // consumed by payment reminders (manual send + jobs)
pub(crate) fn render_template(template: &str, name: &str, amount: &str, count: i64) -> String {
    template
        .replace("{имя}", name)
        .replace("{сумма}", amount)
        .replace("{занятия}", &count.to_string())
}

#[allow(dead_code)] // consumed by payment reminders (manual send + jobs)
fn esc_html(s: &str) -> String {
    tutor_bot::api::esc(s)
}

/// HTML-safe rendering for the bot: values escaped, body trusted.
#[allow(dead_code)] // consumed by payment reminders (manual send + jobs)
pub(crate) fn render_template_html(template: &str, name: &str, amount: &str, count: i64) -> String {
    render_template(template, &esc_html(name), &esc_html(amount), count)
}

fn validate_template(name: &str, text: &str) -> Result<(String, String), String> {
    let name = name.trim();
    let text = text.trim();
    if name.is_empty() {
        return Err("Название шаблона пустое".into());
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(format!("Название длиннее {MAX_NAME_LEN} символов"));
    }
    if text.is_empty() {
        return Err("Текст шаблона пустой".into());
    }
    if text.chars().count() > MAX_TEMPLATE_LEN {
        return Err(format!("Текст шаблона длиннее {MAX_TEMPLATE_LEN} символов"));
    }
    Ok((name.to_string(), text.to_string()))
}

pub(crate) fn list_templates(conn: &Connection) -> Result<Vec<PaymentTemplate>, String> {
    let mut stmt = conn
        .prepare(&format!("{T_SELECT} WHERE deleted_at IS NULL ORDER BY is_system DESC, created_at ASC"))
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], row_to_template).map_err(|e| e.to_string())?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

fn get_template(conn: &Connection, id: &str) -> Result<PaymentTemplate, String> {
    conn.query_row(&format!("{T_SELECT} WHERE id = ?1 AND deleted_at IS NULL"), params![id], row_to_template)
        .map_err(|_| "Шаблон не найден".to_string())
}

pub(crate) fn upsert_template(conn: &Connection, input: &PaymentTemplateInput) -> Result<PaymentTemplate, String> {
    let (name, text) = validate_template(&input.name, &input.text)?;
    let now = Utc::now().to_rfc3339();
    match &input.id {
        Some(id) => {
            let existing = get_template(conn, id)?;
            if existing.is_system {
                return Err("Системный шаблон нельзя изменять".into());
            }
            conn.execute(
                "UPDATE payment_templates SET name = ?1, text = ?2, updated_at = ?3 WHERE id = ?4",
                params![name, text, now, id],
            )
            .map_err(|e| e.to_string())?;
            get_template(conn, id)
        }
        None => {
            let id = Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO payment_templates (id, name, text, is_default, is_system, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 0, 0, ?4, ?4)",
                params![id, name, text, now],
            )
            .map_err(|e| e.to_string())?;
            // First custom template becomes the default automatically —
            // the user made it precisely because the system one does not fit.
            if list_templates(conn)?.iter().filter(|t| !t.is_system).count() == 1 {
                set_default_template(conn, &id)?;
            }
            get_template(conn, &id)
        }
    }
}

pub(crate) fn delete_template(conn: &Connection, id: &str) -> Result<(), String> {
    let t = get_template(conn, id)?;
    if t.is_system {
        return Err("Системный шаблон нельзя удалить".into());
    }
    if t.is_default {
        return Err("Нельзя удалить шаблон по умолчанию — сначала назначьте другой".into());
    }
    conn.execute(
        "UPDATE payment_templates SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![Utc::now().to_rfc3339(), id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Atomic default reassignment — exactly one default at any moment.
pub(crate) fn set_default_template(conn: &Connection, id: &str) -> Result<(), String> {
    get_template(conn, id)?;
    let now = Utc::now().to_rfc3339();
    conn.execute("UPDATE payment_templates SET is_default = 0, updated_at = ?1 WHERE is_default != 0", params![now])
        .map_err(|e| e.to_string())?;
    conn.execute("UPDATE payment_templates SET is_default = 1, updated_at = ?1 WHERE id = ?2", params![now, id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The template automation and the manual button render with: the flagged
/// default, falling back to the system one — which can never be deleted.
#[allow(dead_code)] // consumed by payment reminders (manual send + jobs)
pub(crate) fn default_template(conn: &Connection) -> Result<PaymentTemplate, String> {
    let all = list_templates(conn)?;
    all.iter()
        .find(|t| t.is_default)
        .or_else(|| all.iter().find(|t| t.is_system))
        .cloned()
        .ok_or_else(|| "Нет шаблонов".to_string())
}

// ---------- review quick phrases (settings JSON) ----------

pub(crate) fn get_phrases(conn: &Connection) -> Vec<String> {
    crate::telegram::setting(conn, "review_phrases")
        .and_then(|v| serde_json::from_str::<Vec<String>>(&v).ok())
        .unwrap_or_default()
}

pub(crate) fn set_phrases(conn: &Connection, phrases: &[String]) -> Result<(), String> {
    let mut clean: Vec<String> = Vec::new();
    for p in phrases {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        if p.chars().count() > MAX_PHRASE_LEN {
            return Err(format!("Фраза длиннее {MAX_PHRASE_LEN} символов"));
        }
        if clean.iter().any(|c| c == p) {
            continue;
        }
        clean.push(p.to_string());
    }
    if clean.len() > MAX_PHRASES {
        return Err(format!("Не больше {MAX_PHRASES} фраз"));
    }
    let json = serde_json::to_string(&clean).map_err(|e| e.to_string())?;
    conn.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('review_phrases', ?1)", params![json])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ---------- tauri commands ----------

#[tauri::command]
pub fn payment_template_list(state: tauri::State<AppState>) -> Result<Vec<PaymentTemplate>, String> {
    state.pool.with_conn(list_templates)
}

#[tauri::command]
pub fn payment_template_upsert(state: tauri::State<AppState>, input: PaymentTemplateInput) -> Result<PaymentTemplate, String> {
    state.pool.with_conn(|conn| upsert_template(conn, &input))
}

#[tauri::command]
pub fn payment_template_delete(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| delete_template(conn, &id))
}

#[tauri::command]
pub fn payment_template_set_default(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|conn| set_default_template(conn, &id))
}

#[tauri::command]
pub fn review_phrases_get(state: tauri::State<AppState>) -> Result<Vec<String>, String> {
    state.pool.with_conn(|conn| Ok(get_phrases(conn)))
}

#[tauri::command]
pub fn review_phrases_set(state: tauri::State<AppState>, phrases: Vec<String>) -> Result<(), String> {
    state.pool.with_conn(|conn| set_phrases(conn, &phrases))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations;

    fn mem_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrations::run(&conn).unwrap();
        conn
    }

    fn input(name: &str, text: &str) -> PaymentTemplateInput {
        PaymentTemplateInput { id: None, name: name.into(), text: text.into() }
    }

    #[test]
    fn system_template_seeded_and_immutable() {
        let conn = mem_db();
        let all = list_templates(&conn).unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].is_system && all[0].is_default);
        let mut edit = input("x", "y");
        edit.id = Some(all[0].id.clone());
        assert!(upsert_template(&conn, &edit).is_err());
        assert!(delete_template(&conn, &all[0].id).is_err());
    }

    #[test]
    fn first_custom_template_becomes_default() {
        let conn = mem_db();
        let t = upsert_template(&conn, &input("Мой", "текст {имя}")).unwrap();
        assert!(get_template(&conn, &t.id).unwrap().is_default);
        // and the system one lost the flag — exactly one default
        assert_eq!(list_templates(&conn).unwrap().iter().filter(|t| t.is_default).count(), 1);
    }

    #[test]
    fn default_cannot_be_deleted_until_reassigned() {
        let conn = mem_db();
        let t1 = upsert_template(&conn, &input("Первый", "а")).unwrap();
        assert!(delete_template(&conn, &t1.id).is_err());
        let t2 = upsert_template(&conn, &input("Второй", "б")).unwrap();
        set_default_template(&conn, &t2.id).unwrap();
        delete_template(&conn, &t1.id).unwrap();
        // default falls back correctly and survives deletion of others
        assert_eq!(default_template(&conn).unwrap().id, t2.id);
        delete_template(&conn, &t2.id).err().unwrap();
    }

    #[test]
    fn render_substitutes_plain_and_escapes_html_values() {
        let got = render_template("Привет, {имя}! Долг {сумма}, занятий: {занятия}.", "Иван", "90 BYN", 3);
        assert_eq!(got, "Привет, Иван! Долг 90 BYN, занятий: 3.");
        // HTML: user-controlled names cannot break the bot message markup
        let got = render_template_html("{имя}", "<b>хитрый</b> & co", "1 BYN", 1);
        assert_eq!(got, "&lt;b&gt;хитрый&lt;/b&gt; &amp; co");
        // template body stays raw — the tutor's own markup is trusted
        let got = render_template_html("<b>{сумма}</b>", "Иван", "90 BYN", 1);
        assert_eq!(got, "<b>90 BYN</b>");
    }

    #[test]
    fn phrases_dedupe_trim_validate() {
        let conn = mem_db();
        assert!(get_phrases(&conn).is_empty());
        set_phrases(&conn, &["  активно работал ".into(), "отвлекался".into(), "активно работал".into(), "  ".into()]).unwrap();
        assert_eq!(get_phrases(&conn), vec!["активно работал", "отвлекался"]);
        let long = "а".repeat(101);
        assert!(set_phrases(&conn, &[long]).is_err());
    }
}
