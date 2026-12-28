//! Update handling: reply keyboard, commands, settings toggles, action callbacks.
//! Message *building* lives in `tutor_bot::messages` — this file only wires
//! it to the local database and the interactive flow.

use super::api::{Bot, CallbackQuery, Message, Update};
use super::{
    create_ref, day_occurrences, is_running, lang, open_db, owner_chat, parse_callback,
    resolve_ref, set_setting, setting,
};
use crate::occurrences::{self, Occ};
use chrono::{Datelike, Duration, NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde_json::Value;
use tutor_bot::homework_wizard::{wizard_text_input, TextStep, WizardSession};
use tutor_bot::review_wizard::{review_text_input, ReviewSession, ReviewTextStep};
use tutor_bot::messages::{self, DebtItem, LessonSnapshot};

// ---------- settings (thin DB wrappers over the shared parsers) ----------

pub fn offsets(conn: &Connection) -> Vec<i64> {
    messages::parse_offsets(setting(conn, "tg_offsets"))
}

pub fn field_flags(conn: &Connection) -> Vec<String> {
    messages::parse_fields(setting(conn, "tg_fields"))
}

pub fn reply_keyboard(t: &super::texts::T) -> Value {
    messages::reply_keyboard(t)
}

/// Inline picker rows of a day list: one button per lesson opens its card.
fn day_actions(conn: &Connection, occs: &[Occ], tz: chrono_tz::Tz) -> Option<Value> {
    messages::day_actions_markup(occs, tz, |id| create_ref(conn, id))
}

// ---------- poll loop ----------

pub async fn poll_loop(bot: Bot, run_id: u64) {
    let mut offset: i64 = open_db()
        .ok()
        .and_then(|c| setting(&c, "tg_offset").and_then(|v| v.parse().ok()))
        .unwrap_or(0);
    let mut had_error = false;
    loop {
        if !is_running(run_id) { return; }
        match bot.get_updates(offset, 25).await {
            Ok(updates) => {
                // A recovered poll clears the last recorded error.
                if had_error {
                    had_error = false;
                    if let Ok(conn) = open_db() {
                        let _ = conn.execute("DELETE FROM settings WHERE key = 'tg_last_error'", []);
                    }
                }
                let n = updates.len() as i64;
                for u in updates {
                    offset = u.update_id + 1;
                    if let Err(e) = handle_update(&bot, u).await {
                        eprintln!("tg update error: {e}");
                    }
                }
                // Persist offset only periodically, not per update.
                if n > 0 && offset % 20 < n {
                    if let Ok(conn) = open_db() {
                        let _ = set_setting(&conn, "tg_offset", &offset.to_string());
                    }
                }
            }
            Err(e) => {
                eprintln!("tg poll error: {e}");
                had_error = true;
                if let Ok(conn) = open_db() {
                    let _ = set_setting(&conn, "tg_last_error", &e);
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    }
}

pub(crate) async fn handle_update(bot: &Bot, u: Update) -> Result<(), String> {
    if let Some(m) = u.message {
        handle_message(bot, m).await
    } else if let Some(cb) = u.callback_query {
        handle_callback(bot, cb).await
    } else {
        Ok(())
    }
}

async fn handle_message(bot: &Bot, m: Message) -> Result<(), String> {
    let conn = open_db()?;
    let t = lang(&conn);
    let text = m.text.clone().unwrap_or_default();
    let chat_id = m.chat.id;

    // Pairing: owner not yet linked and message is the pairing code.
    if owner_chat(&conn).is_none() {
        let code = setting(&conn, "tg_pair_code");
        let exp = setting(&conn, "tg_pair_exp")
            .and_then(|v| v.parse::<chrono::DateTime<Utc>>().ok());
        let valid = code.as_deref() == Some(text.trim())
            && exp.map(|e| e > Utc::now()).unwrap_or(false);
        if valid {
            conn.execute(
                "INSERT OR REPLACE INTO telegram_chats (chat_id, role, student_id, title, linked_at) VALUES (?1, 'owner', NULL, ?2, ?3)",
                params![chat_id, m.from.and_then(|u| u.username).unwrap_or_default(), Utc::now().to_rfc3339()],
            ).map_err(|e| e.to_string())?;
            let _ = conn.execute("DELETE FROM settings WHERE key IN ('tg_pair_code','tg_pair_exp')", []);
            bot.send(chat_id, t.code_ok(), Some(messages::reply_keyboard(&t)), false).await?;
        } else {
            bot.send(chat_id, if text.trim() == "/start" { t.welcome() } else { t.code_bad() }, None, false).await?;
        }
        return Ok(());
    }

    let Some(owner) = owner_chat(&conn) else { return Ok(()) };
    if chat_id != owner {
        return Ok(()); // ignore strangers
    }

    let fields = field_flags(&conn);
    let tz = occurrences::timezone(&conn);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let body = text.trim();
    let normalized = body.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();

    let kind = if normalized == "/start" || normalized == t.today().to_lowercase() || normalized == "/today" {
        "today"
    } else if normalized == t.tomorrow().to_lowercase() || normalized == "/tomorrow" {
        "tomorrow"
    } else if normalized == t.week().to_lowercase() || normalized == "/week" {
        "week"
    } else if normalized == t.morning_digest().to_lowercase() || normalized == "/morning" {
        "morning"
    } else if normalized == t.evening_digest().to_lowercase() || normalized == "/evening" {
        "evening"
    } else if normalized == t.debts().to_lowercase() || normalized == "/debts" {
        "debts"
    } else if normalized == t.stats().to_lowercase() || normalized == "/stats" {
        "stats"
    } else if normalized == t.settings().to_lowercase() || normalized == "/settings" {
        "settings"
    } else {
        "unknown"
    };

    // A menu command while the wizard is open leaves the wizard silently:
    // keyboard buttons send plain text, and «Сегодня» must never become
    // homework text. Only true free text feeds the wizard.
    if wizard_load(&conn).is_some() && kind != "unknown" {
        wizard_clear(&conn);
    }
    if rwizard_load(&conn).is_some() && kind != "unknown" {
        rwizard_clear(&conn);
    }
    // Active review wizard eats free-text input until finished or cancelled.
    if let Some(session) = rwizard_load(&conn) {
        if body.eq_ignore_ascii_case("/cancel") {
            rwizard_clear(&conn);
            bot.send(chat_id, t.rv_cancelled(), None, false).await?;
            return Ok(());
        }
        match review_text_input(body) {
            ReviewTextStep::NeedText => {
                bot.send(chat_id, t.rv_ask_text(), Some(messages::review_text_markup(&t)), false).await?;
            }
            ReviewTextStep::TooLong => {
                bot.send(chat_id, t.rv_too_long(), Some(messages::review_text_markup(&t)), false).await?;
            }
            ReviewTextStep::Done { text } => {
                finish_review_wizard(&conn, &session, &text)?;
                bot.send(chat_id, &messages::review_confirmation(&t, &text), None, false).await?;
            }
        }
        return Ok(());
    }
    // Active homework wizard eats free-text input until finished or cancelled.
    if let Some(session) = wizard_load(&conn) {
        if body.eq_ignore_ascii_case("/cancel") {
            wizard_clear(&conn);
            bot.send(chat_id, t.hw_cancelled(), None, false).await?;
            return Ok(());
        }
        match wizard_text_input(&session, body, today) {
            TextStep::NeedText => {
                bot.send(chat_id, t.hw_ask_text(), Some(messages::hw_text_markup(&t)), false).await?;
            }
            TextStep::TooLong => {
                bot.send(chat_id, t.hw_too_long(), Some(messages::hw_text_markup(&t)), false).await?;
            }
            TextStep::ToDue { text } => {
                let session = WizardSession { text: Some(text), ..session };
                wizard_save(&conn, &session)?;
                let (next, week) = due_labels(&conn, &session.student_id, &t);
                bot.send(chat_id, t.hw_ask_due(), Some(messages::hw_due_markup(&t, next.as_deref(), &week)), false).await?;
            }
            TextStep::DueDate { text, due } => {
                finish_wizard(&conn, &session, &text, Some(due))?;
                bot.send(chat_id, &messages::hw_confirmation(&t, &text), None, false).await?;
            }
            TextStep::BadDate => {
                let (next, week) = due_labels(&conn, &session.student_id, &t);
                bot.send(chat_id, t.hw_bad_date(), Some(messages::hw_due_markup(&t, next.as_deref(), &week)), false).await?;
            }
        }
        return Ok(());
    }


    match kind {
        "today" => {
            // Smart «today»: once every lesson of the day is finished there is
            // nothing actionable left — the command answers with tomorrow's
            // card honestly titled «Завтра».
            let occs = day_occurrences(&conn, today)?;
            let all_done = !occs.is_empty() && occs.iter().all(|o| o.status != "scheduled");
            let (date, title) = if all_done { (today + Duration::days(1), t.tomorrow()) } else { (today, t.today()) };
            let occs = if all_done { day_occurrences(&conn, date)? } else { occs };
            let markup = day_actions(&conn, &occs, tz).unwrap_or(Value::Null);
            bot.send(
                chat_id,
                &messages::day_message(&t, date, &occs, tz, &fields, title),
                if markup.is_null() { None } else { Some(markup) },
                true,
            ).await?;
        }
        "tomorrow" => {
            let d = today + Duration::days(1);
            let occs = day_occurrences(&conn, d)?;
            let markup = day_actions(&conn, &occs, tz).unwrap_or(Value::Null);
            bot.send(chat_id, &messages::day_message(&t, d, &occs, tz, &fields, t.tomorrow()), if markup.is_null() { None } else { Some(markup) }, true).await?;
        }
        "week" => {
            // Same range as the app's week view: Monday–Sunday.
            let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
            let occs = occurrences::collect(&conn, tz, monday, monday + Duration::days(6))?;
            bot.send(chat_id, &messages::week_message(&t, monday, &occs, tz, &fields, today), None, true).await?;
        }
        "morning" => {
            let occs = day_occurrences(&conn, today)?;
            let msg = if occs.is_empty() { t.free_day().to_string() } else { messages::day_message(&t, today, &occs, tz, &fields, t.morning_digest()) };
            bot.send(chat_id, &msg, day_actions(&conn, &occs, tz), true).await?;
        }
        "evening" => {
            let occs = day_occurrences(&conn, today)?;
            let now = Utc::now();
            let markup = if messages::unmarked_count(&occs, now) > 0 { day_actions(&conn, &occs, tz) } else { None };
            bot.send(chat_id, &messages::evening_summary(&t, &occs, &fields, now), markup, true).await?;
        }
        "debts" => {
            let items = debt_items(&conn, tz)?;
            let text = messages::debts_message(&t, &items);
            let markup = messages::debts_markup(&t, &items);
            bot.send(chat_id, &text, markup, true).await?;
        }
        "stats" => {
            bot.send(chat_id, &stats_message(&t, &conn, tz)?, None, true).await?;
        }
        "settings" => {
            let offs = offsets(&conn);
            let text = format!("<b>{}</b>\n<i>{}</i>", t.settings(), t.settings_hint());
            bot.send(chat_id, &text, Some(messages::settings_markup(&t, &offs, &fields)), true).await?;
        }
        _ => {
            bot.send(chat_id, t.not_linked(), Some(messages::reply_keyboard(&t)), true).await?;
        }
    }
    Ok(())
}

/// Month summary of the «📊 Статистика» command: lessons and money of the
/// current month plus the live debt. Aggregation lives here, formatting is
/// shared and tested.
fn stats_message(t: &super::texts::T, conn: &Connection, tz: chrono_tz::Tz) -> Result<String, String> {
    let today = Utc::now().with_timezone(&tz).date_naive();
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).ok_or("bad month")?;
    let last = if today.month() == 12 {
        NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(today.year(), today.month() + 1, 1)
    }.and_then(|d| d.pred_opt()).ok_or("bad month end")?;
    let occs = occurrences::collect(conn, tz, first, last)?;
    let done_list: Vec<&Occ> = occs.iter().filter(|o| o.status == "completed" || o.status == "no_show").collect();
    let mut students: Vec<String> = Vec::new();
    for o in &done_list {
        let key = o.name.to_lowercase();
        if !students.contains(&key) {
            students.push(key);
        }
    }
    let mut earned: Vec<(String, f64)> = Vec::new();
    for o in done_list.iter().filter(|o| o.cost > 0.0) {
        match earned.iter_mut().find(|(c, _)| *c == o.currency) {
            Some((_, v)) => *v += o.cost,
            None => earned.push((o.currency.clone(), o.cost)),
        }
    }
    let mut expected: Vec<(String, f64)> = Vec::new();
    for o in occs.iter().filter(|o| o.status == "scheduled" && o.cost > 0.0) {
        match expected.iter_mut().find(|(c, _)| *c == o.currency) {
            Some((_, v)) => *v += o.cost,
            None => expected.push((o.currency.clone(), o.cost)),
        }
    }
    let mut debt: Vec<(String, f64)> = Vec::new();
    for d in crate::commands::finance::debt_lessons(conn)?.into_iter().filter(|d| !d.debt_archived) {
        match debt.iter_mut().find(|(c, _)| *c == d.currency) {
            Some((_, v)) => *v += d.cost,
            None => debt.push((d.currency.clone(), d.cost)),
        }
    }
    let st = messages::MonthStats {
        done: occs.iter().filter(|o| o.status == "completed").count() as i64,
        students: students.len() as i64,
        earned,
        expected,
        debt,
    };
    let month = format!("{} {}", messages::month_name(t, today.month()), today.year());
    Ok(messages::stats_message(t, &month, &st))
}

/// Live debt items for the debts list: non-archived debt entries become
/// `DebtItem`s carrying their ref and day label for the one-tap pay buttons.
fn debt_items(conn: &Connection, tz: chrono_tz::Tz) -> Result<Vec<DebtItem>, String> {
    Ok(crate::commands::finance::debt_lessons(conn)?
        .into_iter()
        .filter(|d| !d.debt_archived)
        .map(|d| {
            let day_label = d
                .start_at
                .parse::<chrono::DateTime<Utc>>()
                .map(|dt| dt.with_timezone(&tz).format("%d.%m").to_string())
                .unwrap_or_default();
            DebtItem {
                student_name: d.student_name,
                cost: d.cost,
                currency: d.currency,
                ref_id: create_ref(conn, &d.lesson_id),
                day_label,
            }
        })
        .collect())
}

// ---------- homework wizard ----------

pub(crate) fn wizard_load(conn: &Connection) -> Option<WizardSession> {
    setting(conn, "hw_wizard").and_then(|v| serde_json::from_str(&v).ok())
}

pub(crate) fn wizard_save(conn: &Connection, session: &WizardSession) -> Result<(), String> {
    set_setting(conn, "hw_wizard", &serde_json::to_string(session).map_err(|e| e.to_string())?)
}

pub(crate) fn wizard_clear(conn: &Connection) {
    let _ = conn.execute("DELETE FROM settings WHERE key = 'hw_wizard'", []);
}

pub(crate) fn rwizard_load(conn: &Connection) -> Option<ReviewSession> {
    setting(conn, "review_wizard").and_then(|v| serde_json::from_str(&v).ok())
}

fn rwizard_save(conn: &Connection, session: &ReviewSession) -> Result<(), String> {
    set_setting(conn, "review_wizard", &serde_json::to_string(session).map_err(|e| e.to_string())?)
}

fn rwizard_clear(conn: &Connection) {
    let _ = conn.execute("DELETE FROM settings WHERE key = 'review_wizard'", []);
}

/// All members of an occurrence with display names, ordered by name for a
/// stable picker. Membership of series instances lives on the parent row.
fn members_of_occ(conn: &Connection, occ_id: &str) -> Vec<(String, String)> {
    let row_id = occ_id.split('@').next().unwrap_or(occ_id);
    let mut stmt = match conn.prepare(
        "SELECT s.id, s.name FROM lesson_students ls JOIN students s ON s.id = ls.student_id WHERE ls.lesson_id = ?1 ORDER BY s.name",
    ) {
        Ok(st) => st,
        Err(_) => return Vec::new(),
    };
    stmt.query_map(params![row_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
}

/// The one student of a single-student occurrence, None for groups/empty.
/// Membership of series instances lives on the parent row — `occ_id`'s part
/// before `@` covers both singles and generated instances.
pub(crate) fn single_student_of_occ(conn: &Connection, occ_id: &str) -> Option<String> {
    let row_id = occ_id.split('@').next().unwrap_or(occ_id);
    let mut stmt = conn
        .prepare("SELECT student_id FROM lesson_students WHERE lesson_id = ?1")
        .ok()?;
    let ids: Vec<String> = stmt
        .query_map(params![row_id], |r| r.get(0))
        .ok()?
        .filter_map(|r| r.ok())
        .collect();
    if ids.len() == 1 { ids.into_iter().next() } else { None }
}

/// Re-resolve an occurrence id to the expanded `Occ` (for its canonical slot key).
/// Expands just the slot's own day — cheap and exact.
fn find_occ(conn: &Connection, occ_id: &str) -> Option<Occ> {
    let tz = occurrences::timezone(conn);
    let date = if let Some((_, ymd)) = occ_id.split_once('@') {
        NaiveDate::parse_from_str(ymd, "%Y%m%d").ok()?
    } else {
        let start: String = conn
            .query_row("SELECT start_at FROM lessons WHERE id = ?1", [occ_id], |r| r.get(0))
            .ok()?;
        start.parse::<chrono::DateTime<Utc>>().ok()?.with_timezone(&tz).date_naive()
    };
    occurrences::collect(conn, tz, date, date)
        .ok()?
        .into_iter()
        .find(|o| o.id == occ_id)
}

fn fmt_ddmm(date: NaiveDate) -> String {
    date.format("%d.%m").to_string()
}

fn due_labels(conn: &Connection, student_id: &str, t: &super::texts::T) -> (Option<String>, String) {
    let tz = occurrences::timezone(conn);
    let today = Utc::now().with_timezone(&tz).date_naive();
    let next = crate::commands::homework::next_lesson_date_for_student(conn, student_id)
        .and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
        .map(|d| t.hw_due_next(&fmt_ddmm(d)));
    let week = t.hw_due_week(&fmt_ddmm(today + Duration::days(7)));
    (next, week)
}

fn finish_wizard(
    conn: &Connection,
    session: &WizardSession,
    text: &str,
    due_at: Option<String>,
) -> Result<(), String> {
    crate::commands::homework::insert_homework(
        conn,
        &crate::models::HomeworkInput {
            student_id: session.student_id.clone(),
            text: text.to_string(),
            due_at,
            lesson_key: Some(session.lesson_key.clone()),
        },
    )?;
    wizard_clear(conn);
    Ok(())
}

fn finish_review_wizard(conn: &Connection, session: &ReviewSession, text: &str) -> Result<(), String> {
    // Merge, not overwrite: the bot only knows about the text. When a review
    // of this triple already exists (written in the app), its mood, phrase
    // and visibility survive — the bot never asks about them.
    let existing = conn
        .query_row(
            "SELECT mood, phrase, visible_to_student FROM lesson_reviews WHERE lesson_id = ?1 AND lesson_date = ?2 AND student_id = ?3 AND deleted_at IS NULL",
            params![session.lesson_row_id, session.lesson_date, session.student_id],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .ok();
    let (mood, phrase, visible) = existing.unwrap_or((None, None, true));
    crate::commands::reviews::upsert_review(
        conn,
        &crate::models::ReviewInput {
            lesson_id: session.lesson_row_id.clone(),
            lesson_date: session.lesson_date.clone(),
            student_id: session.student_id.clone(),
            mood,
            phrase,
            text: Some(text.to_string()),
            visible_to_student: visible,
        },
    )?;
    rwizard_clear(conn);
    Ok(())
}

// ---------- callbacks ----------

async fn handle_callback(bot: &Bot, cb: CallbackQuery) -> Result<(), String> {
    let conn = open_db()?;
    let t = lang(&conn);
    let chat_id = cb.message.as_ref().map(|m| m.chat.id).unwrap_or(0);
    let msg_id = cb.message.as_ref().map(|m| m.message_id).unwrap_or(0);
    if Some(chat_id) != owner_chat(&conn) {
        return bot.answer_callback(&cb.id, Some(t.no_access())).await.map(|_| ());
    }
    let data = cb.data.clone().unwrap_or_default();
    if data == "noop" {
        return bot.answer_callback(&cb.id, None).await.map(|_| ());
    }
    let Some(d) = parse_callback(&data) else {
        return bot.answer_callback(&cb.id, None).await.map(|_| ());
    };

    match d.a.as_str() {
        "o" => {
            let v: i64 = d.v.as_deref().unwrap_or("0").parse().unwrap_or(0);
            let mut list = offsets(&conn);
            if list.contains(&v) { list.retain(|x| *x != v) } else { list.push(v); list.sort_unstable(); }
            if list.is_empty() { list.push(60); }
            set_setting(&conn, "tg_offsets", &list.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","))?;
            bot.answer_callback(&cb.id, None).await.ok();
            let fields = field_flags(&conn);
            bot.edit_markup(chat_id, msg_id, Some(messages::settings_markup(&t, &offsets(&conn), &fields))).await?;
        }
        "f" => {
            let v = d.v.clone().unwrap_or_default();
            let mut list = field_flags(&conn);
            if list.contains(&v) { list.retain(|x| *x != v) } else { list.push(v); }
            if list.is_empty() { list.push("student".into()); }
            set_setting(&conn, "tg_fields", &list.join(","))?;
            bot.answer_callback(&cb.id, None).await.ok();
            bot.edit_markup(chat_id, msg_id, Some(messages::settings_markup(&t, &offsets(&conn), &field_flags(&conn)))).await?;
        }
        "m" => {
            bot.answer_callback(&cb.id, None).await.ok();
            bot.send(chat_id, t.settings(), None, true).await?;
        }
        "v" => {
            // Lesson card from a picker button: details + context actions.
            bot.answer_callback(&cb.id, None).await.ok();
            if let Some(occ_id) = resolve_ref(&conn, d.r.unwrap_or_default()) {
                if let Some(occ) = find_occ(&conn, &occ_id) {
                    let tz = occurrences::timezone(&conn);
                    let fields = field_flags(&conn);
                    let single = single_student_of_occ(&conn, &occ_id).is_some();
                    let origin = d.k.as_deref().unwrap_or("");
                    let opts = messages::CardOpts {
                        ref_id: d.r.unwrap_or_default(),
                        single,
                        origin,
                    };
                    let (text, markup) =
                        messages::card_view(&t, &occ, tz, &fields, &opts, Utc::now());
                    bot.edit_text(chat_id, msg_id, &text, Some(markup)).await?;
                }
            }
        }
        "x" => {
            // Cancel confirmation: a self-contained static card (rich-safe —
            // full re-render, no markup-only swap).
            bot.answer_callback(&cb.id, Some(t.confirm_cancel())).await.ok();
            let r = d.r.unwrap_or_default();
            let origin = d.k.as_deref().unwrap_or("");
            if let Some(occ_id) = resolve_ref(&conn, r) {
                if let Some(occ) = find_occ(&conn, &occ_id) {
                    let tz = occurrences::timezone(&conn);
                    let (text, markup) = messages::cancel_confirm(&t, &occ, tz, r, origin);
                    bot.edit_text(chat_id, msg_id, &text, Some(markup)).await?;
                }
            }
        }
        "b" => {
            // Back to the hosting message: day list (k=d), debts (k=b) or
            // the standalone reminder — each re-rendered whole.
            bot.answer_callback(&cb.id, None).await.ok();
            let tz = occurrences::timezone(&conn);
            if let Some(occ_id) = resolve_ref(&conn, d.r.unwrap_or_default()) {
                match d.k.as_deref() {
                    Some("d") => {
                        if let Some(date) = occ_local_date(&conn, &occ_id, tz) {
                            if let Ok(occs) = day_occurrences(&conn, date) {
                                let fields = field_flags(&conn);
                                let text = messages::day_message(&t, date, &occs, tz, &fields, "");
                                bot.edit_text(chat_id, msg_id, &text, day_actions(&conn, &occs, tz)).await?;
                            }
                        }
                    }
                    Some("b") => {
                        let items = debt_items(&conn, tz)?;
                        let text = messages::debts_message(&t, &items);
                        let markup = messages::debts_markup(&t, &items);
                        bot.edit_text(chat_id, msg_id, &text, markup).await?;
                    }
                    _ => {
                        if let Some(occ) = find_occ(&conn, &occ_id) {
                            let fields = field_flags(&conn);
                            let left = (occ.start_utc - Utc::now()).num_minutes().max(0);
                            let text = messages::reminder_text(&t, &occ, tz, &fields, left);
                            let single = single_student_of_occ(&conn, &occ_id).is_some();
                            let markup = messages::actions_markup(
                                &t, &occ, d.r.unwrap_or_default(), single, Utc::now(), "",
                            );
                            bot.edit_text(chat_id, msg_id, &text, Some(markup)).await?;
                        }
                    }
                }
            }
        }
        "h" => {
            // Start the wizard: only single-student lessons can receive homework.
            bot.answer_callback(&cb.id, None).await.ok();
            rwizard_clear(&conn);
            if let Some(occ_id) = resolve_ref(&conn, d.r.unwrap_or_default()) {
                if let (Some(student_id), Some(occ)) = (single_student_of_occ(&conn, &occ_id), find_occ(&conn, &occ_id)) {
                    let session = WizardSession {
                        lesson_key: occ.slot_key(),
                        student_id,
                        text: None,
                    };
                    wizard_save(&conn, &session)?;
                    bot.send(chat_id, t.hw_ask_text(), Some(messages::hw_text_markup(&t)), false).await?;
                }
            }
        }
        "rv" => {
            // Start the review flow: single-student lessons go straight to the
            // text step, groups pick the student first.
            bot.answer_callback(&cb.id, None).await.ok();
            wizard_clear(&conn);
            if let Some(occ_id) = resolve_ref(&conn, d.r.unwrap_or_default()) {
                let members = members_of_occ(&conn, &occ_id);
                let tz = occurrences::timezone(&conn);
                if let (Some(date), Some(occ)) = (occ_local_date(&conn, &occ_id, tz), find_occ(&conn, &occ_id)) {
                    let lesson_date = date.format("%Y-%m-%d").to_string();
                    if members.len() == 1 {
                        let session = ReviewSession {
                            lesson_row_id: occ.row_id.clone(),
                            lesson_date,
                            student_id: members[0].0.clone(),
                        };
                        rwizard_save(&conn, &session)?;
                        bot.send(chat_id, t.rv_ask_text(), Some(messages::review_text_markup(&t)), false).await?;
                    } else if members.len() > 1 {
                        let r = d.r.unwrap_or_default();
                        let picker: Vec<(String, String)> = members
                            .iter()
                            .take(5)
                            .map(|(id, name)| (id.chars().take(8).collect(), name.clone()))
                            .collect();
                        bot.send(chat_id, t.rv_pick_student(), Some(messages::review_student_markup(&t, r, &picker)), false).await?;
                    }
                }
            }
        }
        "rs" => {
            // Student picked in a group: open the text step for them.
            bot.answer_callback(&cb.id, None).await.ok();
            if let Some(occ_id) = resolve_ref(&conn, d.r.unwrap_or_default()) {
                let prefix = d.v.clone().unwrap_or_default();
                let member = members_of_occ(&conn, &occ_id).into_iter().find(|(id, _)| id.starts_with(&prefix));
                let tz = occurrences::timezone(&conn);
                if let (Some((student_id, _)), Some(date), Some(occ)) = (member, occ_local_date(&conn, &occ_id, tz), find_occ(&conn, &occ_id)) {
                    let session = ReviewSession {
                        lesson_row_id: occ.row_id.clone(),
                        lesson_date: date.format("%Y-%m-%d").to_string(),
                        student_id,
                    };
                    rwizard_save(&conn, &session)?;
                    bot.edit_markup(chat_id, msg_id, None).await.ok();
                    bot.send(chat_id, t.rv_ask_text(), Some(messages::review_text_markup(&t)), false).await?;
                }
            }
        }
        "rc" => {
            rwizard_clear(&conn);
            bot.answer_callback(&cb.id, Some(t.rv_cancelled())).await.ok();
            bot.edit_markup(chat_id, msg_id, None).await.ok();
        }
        "hc" => {
            wizard_clear(&conn);
            bot.answer_callback(&cb.id, Some(t.hw_cancelled())).await.ok();
            bot.edit_markup(chat_id, msg_id, None).await.ok();
        }
        "hn" => {
            bot.answer_callback(&cb.id, None).await.ok();
            bot.edit_markup(chat_id, msg_id, None).await.ok();
        }
        "hd" => {
            let Some(session) = wizard_load(&conn) else {
                bot.answer_callback(&cb.id, None).await.ok();
                return Ok(());
            };
            let Some(text) = session.text.clone() else {
                bot.answer_callback(&cb.id, None).await.ok();
                return Ok(());
            };
            let tz = occurrences::timezone(&conn);
            let today = Utc::now().with_timezone(&tz).date_naive();
            let due = match d.v.as_deref() {
                Some("next") => crate::commands::homework::next_lesson_date_for_student(&conn, &session.student_id),
                Some("week") => Some((today + Duration::days(7)).format("%Y-%m-%d").to_string()),
                _ => None,
            };
            finish_wizard(&conn, &session, &text, due)?;
            bot.answer_callback(&cb.id, None).await.ok();
            bot.edit_text(chat_id, msg_id, &messages::hw_confirmation(&t, &text), None).await.ok();
        }
        "X" | "c" | "n" | "p" => {
            let action = match d.a.as_str() {
                "c" => "completed",
                "n" => "no_show",
                "p" => "paid",
                _ => "cancelled",
            };
            let occ_id = resolve_ref(&conn, d.r.unwrap_or_default());
            let applied = match occ_id.as_deref() {
                Some(occ) => apply_action(&conn, occ, action)?,
                None => None,
            };
            match applied {
                Some((row_id, name)) => {
                    let toast = match action {
                        "completed" => t.done_marked(),
                        "no_show" => t.no_show_marked(),
                        "paid" => t.paid_marked(),
                        _ => t.cancelled_marked(),
                    };
                    bot.answer_callback(&cb.id, Some(toast)).await.ok();
                    let tz = occurrences::timezone(&conn);
                    match d.k.as_deref() {
                        Some("d") => {
                            // Multi-lesson day list: re-render it with fresh statuses.
                            if let Some(date) = occ_id.as_deref().and_then(|o| occ_local_date(&conn, o, tz)) {
                                let occs = day_occurrences(&conn, date)?;
                                let today = Utc::now().with_timezone(&tz).date_naive();
                                let title = if date == today {
                                    t.today()
                                } else if date == today + Duration::days(1) {
                                    t.tomorrow()
                                } else {
                                    ""
                                };
                                let fields = field_flags(&conn);
                                let text = messages::day_message(&t, date, &occs, tz, &fields, title);
                                bot.edit_text(chat_id, msg_id, &text, day_actions(&conn, &occs, tz)).await.ok();
                            }
                        }
                        Some("b") => {
                            // Debts list: the paid row drops out on re-render.
                            let items = debt_items(&conn, tz)?;
                            let text = messages::debts_message(&t, &items);
                            let markup = messages::debts_markup(&t, &items);
                            bot.edit_text(chat_id, msg_id, &text, markup).await.ok();
                        }
                        _ => {
                            // Single-lesson reminder: collapse to the final state.
                            let text = result_text(&t, &conn, &row_id, &name, action, tz);
                            bot.edit_text(chat_id, msg_id, &text, None).await.ok();
                        }
                    }
                    // The wrap-up ritual of the bot: after «Проведено» offer to
                    // assign homework — single-student lessons only, and only
                    // while the question is enabled in the app's settings.
                    if action == "completed" && setting(&conn, "hw_wrapup_enabled").as_deref() != Some("0") {
                        if let (Some(occ), Some(r)) = (occ_id.as_deref(), d.r) {
                            if !members_of_occ(&conn, occ).is_empty() {
                                let with_homework = single_student_of_occ(&conn, occ).is_some();
                                bot.send(chat_id, t.add_what(), Some(messages::after_done_markup(&t, r, with_homework)), false).await?;
                            }
                        }
                    }
                }
                None => {
                    bot.answer_callback(&cb.id, Some("?")).await.ok();
                }
            }
        }
        _ => {
            bot.answer_callback(&cb.id, None).await.ok();
        }
    }
    Ok(())
}

/// Local date of an occurrence id: `parent@YYYYMMDD` parses directly,
/// plain row ids resolve via `lessons.start_at`.
fn occ_local_date(conn: &Connection, occ_id: &str, tz: chrono_tz::Tz) -> Option<NaiveDate> {
    if let Some((_, ymd)) = occ_id.split_once('@') {
        return NaiveDate::parse_from_str(ymd, "%Y%m%d").ok();
    }
    let start: String = conn
        .query_row("SELECT start_at FROM lessons WHERE id = ?1", params![occ_id], |r| r.get(0))
        .ok()?;
    start.parse::<chrono::DateTime<Utc>>().ok().map(|dt| dt.with_timezone(&tz).date_naive())
}

/// Final state a reminder message collapses to after an inline action:
/// the SQL read stays here, the formatting is shared.
fn result_text(t: &super::texts::T, conn: &Connection, row_id: &str, name: &str, action: &str, tz: chrono_tz::Tz) -> String {
    let lesson = conn
        .query_row(
            "SELECT start_at, duration_minutes, subject FROM lessons WHERE id = ?1",
            params![row_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)),
        )
        .ok()
        .map(|(start_at, duration_minutes, subject)| LessonSnapshot { start_at, duration_minutes, subject });
    messages::result_text(t, name, action, lesson.as_ref(), tz)
}

/// Applies a button action to a lesson (materializing series instances).
/// Returns (row id, student name) on success.
fn apply_action(conn: &Connection, occ_id: &str, action: &str) -> Result<Option<(String, String)>, String> {
    let tz = occurrences::timezone(conn);
    let row_id = occurrences::materialize(conn, occ_id, tz)?;
    let meta: Option<(String, String)> = conn
        .query_row("SELECT student_name, payment_status FROM lessons WHERE id = ?1", params![row_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok();
    let Some((stored, old_pay)) = meta else { return Ok(None) };
    let name = crate::commands::lessons::lesson_display_name(conn, &row_id, &stored)
        .unwrap_or(stored);
    let now = Utc::now().to_rfc3339();
    match action {
        "completed" | "no_show" | "cancelled" => {
            conn.execute(
                "UPDATE lessons SET status = ?2, updated_at = ?3 WHERE id = ?1",
                params![row_id, action, now],
            ).map_err(|e| e.to_string())?;
            crate::commands::lessons::log_activity(
                conn, "lesson", "status_changed", Some(&row_id), Some(&name),
                Some("status"), Some("scheduled"), Some(action), Some("telegram"),
            );
        }
        "paid" => {
            conn.execute(
                "UPDATE lessons SET payment_status = 'paid', updated_at = ?2 WHERE id = ?1",
                params![row_id, now],
            ).map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE lesson_students SET payment_status = 'paid' WHERE lesson_id = ?1",
                params![row_id],
            ).map_err(|e| e.to_string())?;
            crate::commands::lessons::log_activity(
                conn, "lesson", "payment_changed", Some(&row_id), Some(&name),
                Some("payment_status"), Some(&old_pay), Some("paid"), Some("telegram"),
            );
        }
        _ => return Ok(None),
    }
    crate::commands::lessons::reconcile_prepaid(conn, &row_id, &[])?;
    Ok(Some((row_id, name)))
}
