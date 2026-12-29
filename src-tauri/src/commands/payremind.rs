//! Manual payment reminder: aggregate the student's open debt, render the
//! template and drop the ready-to-forward text into the tutor's own bot.
//! Automation (scheduled/after-lesson rules) reuses the same aggregation in
//! the jobs task — the shape of the message is identical either way.

use crate::db::AppState;
use crate::models::DebtEntry;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;

/// Aggregate open debt entries per currency. `debt_archived` rows never
/// participate — archived debt is the tutor's own «let it go» marker,
/// and reminders pretend it does not exist. Sorted by currency for
/// deterministic output.
pub(crate) fn aggregate_debt(entries: &[DebtEntry]) -> Vec<(String, f64)> {
    let mut by_currency: BTreeMap<String, f64> = BTreeMap::new();
    for e in entries.iter().filter(|e| !e.debt_archived) {
        *by_currency.entry(e.currency.clone()).or_insert(0.0) += e.cost;
    }
    by_currency.into_iter().filter(|(_, sum)| *sum > 0.0).collect()
}

/// «90 BYN» for one currency, «90 BYN + 50 USD» for several —
/// amounts print like everywhere else in the bot (trailing zeros dropped).
pub(crate) fn format_amounts(by_currency: &[(String, f64)]) -> String {
    by_currency
        .iter()
        .map(|(cur, sum)| format!("{} {}", sum, cur))
        .collect::<Vec<_>>()
        .join(" + ")
}

/// One student's open debt entries out of the canonical debt calculation.
pub(crate) fn student_open_debt(conn: &Connection, student_id: &str) -> Result<Vec<DebtEntry>, String> {
    let all = crate::commands::finance::debt_lessons(conn)?;
    Ok(all.into_iter().filter(|e| e.student_id == student_id).collect())
}

#[tauri::command]
pub async fn send_payment_reminder(
    state: tauri::State<'_, AppState>,
    student_id: String,
    template_id: Option<String>,
) -> Result<(), String> {
    let conn = crate::telegram::open_db()?;
    let _ = &state; // the pool is already open; the bot path uses its own connection like tg_test

    let student_name: String = conn
        .query_row("SELECT name FROM students WHERE id = ?1", params![student_id], |r| r.get(0))
        .map_err(|_| "Ученик не найден".to_string())?;

    let entries = student_open_debt(&conn, &student_id)?;
    let by_currency = aggregate_debt(&entries);
    if by_currency.is_empty() {
        return Err("Нечего напоминать — долга нет".into());
    }
    let count = entries.iter().filter(|e| !e.debt_archived).count() as i64;
    let amount = format_amounts(&by_currency);

    let template = match template_id.as_deref() {
        Some(id) => crate::commands::templates::list_templates(&conn)?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| "Шаблон не найден".to_string())?,
        None => crate::commands::templates::default_template(&conn)?,
    };

    let text = crate::commands::templates::render_template_html(&template.text, &student_name, &amount, count);

    // Привязанный родитель → текст рендерит и шлёт облачный бот (ему —
    // напрямую, владельцу — копия). Облако само решает по выключателю;
    // без родителя — как раньше, готовый текст падает в бот владельца.
    if crate::sync_client::parent_chat_linked(&student_id).await {
        return crate::sync_client::cloud_send_remind(&student_id).await;
    }

    let (bot, chat) = crate::telegram::bot_and_chat(&conn).ok_or("Бот не подключён")?;
    bot.send(chat, &text, None, true).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(currency: &str, cost: f64, archived: bool) -> DebtEntry {
        DebtEntry {
            lesson_id: "l".into(),
            student_id: "s".into(),
            student_name: "Иван".into(),
            subject: String::new(),
            start_at: String::new(),
            status: "completed".into(),
            cost,
            currency: currency.into(),
            debt_archived: archived,
            duration_minutes: 60,
        }
    }

    #[test]
    fn aggregates_per_currency() {
        let entries = vec![entry("BYN", 30.0, false), entry("BYN", 60.0, false), entry("USD", 50.0, false)];
        let got = aggregate_debt(&entries);
        assert_eq!(got, vec![("BYN".to_string(), 90.0), ("USD".to_string(), 50.0)]);
    }

    #[test]
    fn archived_rows_never_count() {
        let entries = vec![entry("BYN", 30.0, true)];
        assert!(aggregate_debt(&entries).is_empty());
    }

    #[test]
    fn zero_sums_drop_out() {
        let entries = vec![entry("BYN", 30.0, false), entry("BYN", -30.0, false)];
        assert!(aggregate_debt(&entries).is_empty());
    }

    #[test]
    fn formats_single_and_multi() {
        assert_eq!(format_amounts(&[("BYN".to_string(), 90.0)]), "90 BYN");
        assert_eq!(
            format_amounts(&[("BYN".to_string(), 90.0), ("USD".to_string(), 50.0)]),
            "90 BYN + 50 USD"
        );
    }

    #[test]
    fn amounts_drop_trailing_zeros() {
        assert_eq!(format_amounts(&[("BYN".to_string(), 90.5)]), "90.5 BYN");
    }
}
