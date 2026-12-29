//! Pure message builders: input data structures, output HTML strings and
//! keyboard markups. No database anywhere — everything arrives as parameters
//! (ref ids for callback buttons are injected, so the host owns the
//! `telegram_refs` table). Shared by the desktop app and the sync host so
//! both bots render byte-identical messages.

use crate::api::esc;
use crate::texts::{lang, L, T};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde_json::{json, Value};
use tutor_core::Occ;

// ---------- settings parsing ----------

/// `tg_offsets` setting: comma-separated minutes, default `[60]`.
pub fn parse_offsets(v: Option<String>) -> Vec<i64> {
    v.map(|v| v.split(',').filter_map(|s| s.parse().ok()).collect())
        .unwrap_or_else(|| vec![60])
}

/// `tg_fields` setting: comma-separated field flags.
pub fn parse_fields(v: Option<String>) -> Vec<String> {
    v.map(|v| v.split(',').map(|s| s.to_string()).collect())
        .unwrap_or_else(|| vec!["student".into(), "time".into(), "link".into(), "subject".into()])
}

/// `language` setting → bot texts.
pub fn texts_for(language: Option<String>) -> T {
    T(lang(&language.unwrap_or_else(|| "ru".into())))
}

// ---------- reply keyboard ----------

/// Выбор языка после привязки — одно сообщение на трёх языках,
/// callback `fam:lang:<code>`.
pub fn lang_pick_markup() -> Value {
    json!({ "inline_keyboard": [[
        { "text": "Русский", "callback_data": "fam:lang:ru" },
        { "text": "Беларуская", "callback_data": "fam:lang:be" },
        { "text": "English", "callback_data": "fam:lang:en" },
    ]] })
}

/// Меню ученика (3 кнопки) и родителя (те же + оплаты).
pub fn family_keyboard(t: &T, role: &str) -> Value {
    let mut rows = vec![json!([
        { "text": t.m_schedule() },
        { "text": t.m_homework() },
        { "text": t.m_reviews() },
    ])];
    if role == "parent" {
        rows.push(json!([{ "text": t.m_payments() }]));
    }
    json!({ "keyboard": rows, "resize_keyboard": true })
}

pub fn reply_keyboard(t: &T) -> Value {
    json!({
        "keyboard": [
            [{ "text": t.today() }, { "text": t.tomorrow() }, { "text": t.week() }],
            [{ "text": t.debts() }, { "text": t.stats() }, { "text": t.settings() }],
        ],
        "resize_keyboard": true,
        "is_persistent": true,
    })
}

// ---------- settings markup ----------

pub const OFFSET_CHOICES: [i64; 5] = [15, 30, 60, 120, 1440];
pub const FIELD_CHOICES: [&str; 8] = ["student", "time", "link", "subject", "duration", "notes", "payment", "cost"];

fn field_label(t: &T, f: &str) -> &'static str {
    match f {
        "student" => t.field_student(),
        "time" => t.field_time(),
        "link" => t.field_link(),
        "subject" => t.field_subject(),
        "duration" => t.field_duration(),
        "notes" => t.field_notes(),
        "payment" => t.field_payment(),
        _ => t.field_cost(),
    }
}

pub fn settings_markup(t: &T, offsets: &[i64], fields: &[String]) -> Value {
    let toggle = |on: bool, label: String| format!("{} {label}", if on { "✅" } else { "⬜" });
    let mut rows: Vec<Value> = Vec::new();
    rows.push(json!([{ "text": t.notify_offsets(), "callback_data": "noop" }]));
    let mut row = Vec::new();
    for m in OFFSET_CHOICES {
        row.push(json!({
            "text": toggle(offsets.contains(&m), t.offset_label(m)),
            "callback_data": format!(r#"{{"a":"o","v":{m}}}"#),
        }));
    }
    rows.push(json!(row));
    rows.push(json!([{ "text": t.msg_fields(), "callback_data": "noop" }]));
    for chunk in FIELD_CHOICES.chunks(4) {
        let mut row = Vec::new();
        for f in chunk {
            row.push(json!({
                "text": toggle(fields.iter().any(|x| x == f), field_label(t, f).to_string()),
                "callback_data": format!(r#"{{"a":"f","v":"{f}"}}"#),
            }));
        }
        rows.push(json!(row));
    }
    json!({ "inline_keyboard": rows })
}

// ---------- action buttons ----------

/// Context-aware action set of one occurrence: what a button may do depends
/// on the lesson's state and clock. A future lesson only gets 🚫/📋 —
/// «проведено» appears once it started; terminal lessons keep payment,
/// homework and review; cancelled keeps nothing but navigation.
/// `origin` marks the hosting message ("d" = day list, "b" = debts, "r"/"" =
/// standalone reminder) so the post-action re-render knows what to redraw.
pub fn actions_markup(t: &T, o: &Occ, ref_id: i64, single: bool, now: DateTime<Utc>, origin: &str) -> Value {
    let cb = |a: &str| {
        if origin.is_empty() {
            format!(r#"{{"a":"{a}","r":{ref_id}}}"#)
        } else {
            format!(r#"{{"a":"{a}","r":{ref_id},"k":"{origin}"}}"#)
        }
    };
    let mut rows: Vec<Value> = Vec::new();
    match o.status.as_str() {
        "scheduled" => {
            if o.start_utc > now {
                // Будущее занятие: отмена и домашка — отмечать рано.
                let mut row = vec![json!({ "text": t.cancel(), "callback_data": cb("x"), "style": "danger" })];
                if single {
                    row.push(json!({ "text": t.hw_assign(), "callback_data": cb("h") }));
                }
                rows.push(json!(row));
            } else {
                // Началось или прошло: полный набор отметок.
                rows.push(json!([
                    { "text": t.done(), "callback_data": cb("c"), "style": "success" },
                    { "text": t.no_show(), "callback_data": cb("n"), "style": "danger" },
                ]));
                let mut row = vec![
                    json!({ "text": t.paid(), "callback_data": cb("p"), "style": "success" }),
                    json!({ "text": t.cancel(), "callback_data": cb("x"), "style": "danger" }),
                ];
                if single {
                    row.push(json!({ "text": t.hw_assign(), "callback_data": cb("h") }));
                }
                rows.push(json!(row));
            }
        }
        "completed" | "no_show" => {
            let mut row: Vec<Value> = Vec::new();
            if o.payment_status != "paid" && o.cost > 0.0 {
                row.push(json!({ "text": t.paid(), "callback_data": cb("p"), "style": "success" }));
            }
            if single {
                row.push(json!({ "text": t.hw_assign(), "callback_data": cb("h") }));
            }
            row.push(json!({ "text": t.rv_button(), "callback_data": cb("rv") }));
            if !row.is_empty() {
                rows.push(json!(row));
            }
        }
        _ => {}
    }
    json!({ "inline_keyboard": rows })
}

/// Card-open parameters: ref + lesson shape + where to return to.
pub struct CardOpts<'a> {
    pub ref_id: i64,
    pub single: bool,
    pub origin: &'a str,
}

/// Single-lesson card: the shared card text plus the context action set and
/// a back row returning to the hosting list (day "d", debts "b", reminder "").
pub fn card_view(
    t: &T,
    o: &Occ,
    tz: chrono_tz::Tz,
    fields: &[String],
    opts: &CardOpts,
    now: DateTime<Utc>,
) -> (String, Value) {
    let text = lesson_card(t, o, tz, fields);
    let (ref_id, origin) = (opts.ref_id, opts.origin);
    let mut kb = actions_markup(t, o, ref_id, opts.single, now, origin)["inline_keyboard"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    kb.push(json!([{ "text": t.back(), "callback_data": format!(r#"{{"a":"b","r":{ref_id},"k":"{origin}"}}"#) }]));
    (text, json!({ "inline_keyboard": kb }))
}

/// Cancel-only keyboard shown while the wizard waits for the assignment text.
pub fn hw_text_markup(t: &T) -> Value {
    json!({ "inline_keyboard": [[{ "text": t.cancel(), "callback_data": r#"{"a":"hc"}"# }]] })
}

/// Due-date step of the homework wizard: next-lesson (when known), +7 days,
/// no-due and cancel. Dates arrive preformatted from the host.
pub fn hw_due_markup(t: &T, next_label: Option<&str>, week_label: &str) -> Value {
    let mut rows: Vec<Value> = Vec::new();
    if let Some(next) = next_label {
        rows.push(json!([{ "text": next, "callback_data": r#"{"a":"hd","v":"next"}"# }]));
    }
    rows.push(json!([{ "text": week_label, "callback_data": r#"{"a":"hd","v":"week"}"# }]));
    rows.push(json!([{ "text": t.hw_due_none(), "callback_data": r#"{"a":"hd","v":"none"}"# }]));
    rows.push(json!([{ "text": t.cancel(), "callback_data": r#"{"a":"hc"}"# }]));
    json!({ "inline_keyboard": rows })
}

/// Morning-digest homework line: present only when there is something
/// to check — zero means silence, not «0».
pub fn digest_homework_line(t: &T, count: i64) -> Option<String> {
    if count > 0 { Some(t.hw_digest_line(count)) } else { None }
}

/// Wizard-finish confirmation: heading plus the assignment text echoed back.
/// The text is user input and the message is HTML — escape it, always.
pub fn hw_confirmation(t: &T, text: &str) -> String {
    format!("{}
{}", t.hw_done(), crate::api::esc(text))
}

/// Follow-up after marking a lesson completed: «Что добавить?» with the
/// homework button only where homework applies (single-student lessons),
/// the review button always and «Ничего» to dismiss.
pub fn after_done_markup(t: &T, ref_id: i64, with_homework: bool) -> Value {
    let mut row: Vec<Value> = Vec::new();
    if with_homework {
        row.push(json!({ "text": t.hw_assign(), "callback_data": format!(r#"{{"a":"h","r":{ref_id}}}"#) }));
    }
    row.push(json!({ "text": t.rv_button(), "callback_data": format!(r#"{{"a":"rv","r":{ref_id}}}"#) }));
    row.push(json!({ "text": t.nothing_btn(), "callback_data": r#"{"a":"hn"}"# }));
    json!({ "inline_keyboard": [row] })
}

/// Student picker of the review wizard for group lessons: one compact
/// button per member (first 8 chars of the uuid keep callback_data short),
/// plus cancel. Names arrive resolved from the host.
pub fn review_student_markup(t: &T, ref_id: i64, students: &[(String, String)]) -> Value {
    let mut rows: Vec<Value> = students
        .iter()
        .map(|(prefix, name)| json!([{ "text": name, "callback_data": format!(r#"{{"a":"rs","r":{ref_id},"v":"{prefix}"}}"#) }]))
        .collect();
    rows.push(json!([{ "text": t.cancel(), "callback_data": r#"{"a":"rc"}"# }]));
    json!({ "inline_keyboard": rows })
}

/// Cancel-only keyboard shown while the review wizard waits for the text.
pub fn review_text_markup(t: &T) -> Value {
    json!({ "inline_keyboard": [[{ "text": t.cancel(), "callback_data": r#"{"a":"rc"}"# }]] })
}

/// Review-finish confirmation: heading plus the text echoed back.
/// The text is user input and the message is HTML — escape it, always.
pub fn review_confirmation(t: &T, text: &str) -> String {
    format!("{}
{}", t.rv_done(), crate::api::esc(text))
}

/// Lesson picker of a day list: one clean row per lesson opens its card —
/// `⚡ HH:MM · Name` matching the list order top-to-bottom. Action buttons
/// live on the card, so a dense day never becomes a wall of buttons.
/// `create_ref` mints (or reuses) the numeric handle of an occurrence id —
/// the host's `telegram_refs` write stays outside this crate.
pub fn day_actions_markup(
    occs: &[Occ],
    tz: chrono_tz::Tz,
    mut create_ref: impl FnMut(&str) -> i64,
) -> Option<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for o in occs.iter().take(10) {
        if o.status == "cancelled" {
            continue;
        }
        let r = create_ref(&o.id);
        let hhmm = o.start_utc.with_timezone(&tz).format("%H:%M");
        rows.push(json!([{
            "text": format!("⚡ {hhmm} · {}", o.name),
            "callback_data": format!(r#"{{"a":"v","r":{r},"k":"d"}}"#),
        }]));
    }
    if rows.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": rows }))
    }
}

// ---------- formatting ----------

fn status_icon(status: &str) -> &'static str {
    match status {
        "completed" => "✅",
        "no_show" => "❌",
        "cancelled" => "🚫",
        _ => "🕓",
    }
}

/// Shared lesson card: `🕓 <code>HH:MM–HH:MM</code> · <b>Name</b>` plus a
/// details line (subject · duration · cost · payment), a link row and
/// notes hidden behind an expandable spoiler. Cancelled lessons are
/// struck through.
pub fn lesson_card(t: &T, o: &Occ, tz: chrono_tz::Tz, fields: &[String]) -> String {
    let s = o.start_utc.with_timezone(&tz);
    let e = s + Duration::minutes(o.duration_minutes);
    let has = |f: &str| fields.iter().any(|x| x == f);

    let head = format!(
        "<code>{}–{}</code> · <b>{}</b>",
        s.format("%H:%M"),
        e.format("%H:%M"),
        esc(&o.name),
    );
    let head = if o.status == "cancelled" { format!("<s>{head}</s>") } else { head };
    let mut card = format!("{} {head}", status_icon(&o.status));

    let mut details: Vec<String> = Vec::new();
    if has("subject") && !o.subject.is_empty() {
        details.push(esc(&o.subject));
    }
    if has("duration") {
        details.push(t.minutes(o.duration_minutes));
    }
    if has("cost") && o.cost > 0.0 {
        details.push(format!("{} {}", o.cost, esc(&o.currency)));
    }
    if has("payment") {
        details.push(format!(
            "{} {}",
            if o.payment_status == "paid" { "💰" } else { "💸" },
            if o.payment_status == "paid" { t.paid_label() } else { t.unpaid_word() },
        ));
    }
    if !details.is_empty() {
        card.push_str(&format!("\n{}", details.join(" · ")));
    }
    if has("link") {
        if let Some(l) = &o.link {
            card.push_str(&format!("\n<a href=\"{}\">🔗 {}</a>", esc(l), t.link_text()));
        }
    }
    if has("notes") {
        if let Some(n) = &o.notes {
            let n = n.trim();
            if !n.is_empty() {
                card.push_str(&format!("\n<blockquote expandable>📝 {}</blockquote>", esc(n)));
            }
        }
    }
    card
}

fn day_stats(t: &T, occs: &[Occ]) -> String {
    let done = occs.iter().filter(|o| o.status == "completed").count();
    let left = occs.iter().filter(|o| o.status == "scheduled").count();
    let noshow = occs.iter().filter(|o| o.status == "no_show").count();
    let cancelled = occs.iter().filter(|o| o.status == "cancelled").count();
    let mut parts = vec![format!("{} · {}", t.lessons_count(occs.len() as i64), t.stats_done(done))];
    if left > 0 { parts.push(t.stats_left(left)); }
    if noshow > 0 { parts.push(format!("{} ❌", noshow)); }
    if cancelled > 0 { parts.push(format!("{} 🚫", cancelled)); }
    // Expected revenue for the day, one sum per currency.
    let mut sums: Vec<(String, f64)> = Vec::new();
    for o in occs.iter().filter(|o| o.status != "cancelled" && o.cost > 0.0) {
        match sums.iter_mut().find(|(c, _)| *c == o.currency) {
            Some((_, v)) => *v += o.cost,
            None => sums.push((o.currency.clone(), o.cost)),
        }
    }
    for (cur, sum) in sums {
        parts.push(format!("≈ {} {}", sum, esc(&cur)));
    }
    parts.join(" · ")
}

pub fn day_message(t: &T, date: NaiveDate, occs: &[Occ], tz: chrono_tz::Tz, fields: &[String], title: &str) -> String {
    // Titles with their own emoji ("🌅 …") keep it; plain ones get 📅.
    let head = match title.chars().next() {
        None => format!("📅 {}", full_date(t, date)),
        Some(c) if c.is_alphanumeric() => format!("📅 {title} · {}", full_date(t, date)),
        _ => format!("{title} · {}", full_date(t, date)),
    };
    if occs.is_empty() {
        return format!("<b>{head}</b>\n{}", t.no_lessons());
    }
    let mut s = format!(
        "<b>{head}</b>\n<blockquote>{}</blockquote>\n",
        day_stats(t, occs),
    );
    for o in occs {
        s.push_str(&lesson_card(t, o, tz, fields));
        s.push_str("\n\n");
    }
    s.trim_end().to_string()
}

fn pick3(t: &T, ru: &'static str, en: &'static str, be: &'static str) -> &'static str {
    match t.0 { L::Ru => ru, L::En => en, L::Be => be }
}

/// Расписание для семейного контура: дата, время, длительность, ссылка
/// на онлайн-урок. Цен и статусов оплаты здесь нет — и не будет.
pub fn fam_schedule_message(t: &T, occs: &[Occ], tz: chrono_tz::Tz) -> String {
    if occs.is_empty() {
        return t.fam_no_lessons().to_string();
    }
    let mut s = format!("<b>{}</b>\n", t.fam_schedule_title());
    for o in occs {
        let local = o.start_utc.with_timezone(&tz);
        s.push_str(&format!(
            "• {} ({}) {} — {}\n",
            local.format("%d.%m"),
            weekday_name(t, local.date_naive()),
            local.format("%H:%M"),
            t.fam_min(o.duration_minutes),
        ));
        if let Some(link) = &o.link {
            if !link.is_empty() {
                s.push_str(&format!("   🔗 {link}\n"));
            }
        }
    }
    s
}

pub fn weekday_name(t: &T, d: NaiveDate) -> &'static str {
    let (ru, en, be) = match d.weekday() {
        chrono::Weekday::Mon => ("Пн", "Mon", "Пн"),
        chrono::Weekday::Tue => ("Вт", "Tue", "Аў"),
        chrono::Weekday::Wed => ("Ср", "Wed", "Ср"),
        chrono::Weekday::Thu => ("Чт", "Thu", "Чц"),
        chrono::Weekday::Fri => ("Пт", "Fri", "Пт"),
        chrono::Weekday::Sat => ("Сб", "Sat", "Сб"),
        chrono::Weekday::Sun => ("Вс", "Sun", "Нд"),
    };
    pick3(t, ru, en, be)
}

fn weekday_full(t: &T, d: NaiveDate) -> &'static str {
    let (ru, en, be) = match d.weekday() {
        chrono::Weekday::Mon => ("Понедельник", "Monday", "Панядзелак"),
        chrono::Weekday::Tue => ("Вторник", "Tuesday", "Аўторак"),
        chrono::Weekday::Wed => ("Среда", "Wednesday", "Серада"),
        chrono::Weekday::Thu => ("Четверг", "Thursday", "Чацвер"),
        chrono::Weekday::Fri => ("Пятница", "Friday", "Пятніца"),
        chrono::Weekday::Sat => ("Суббота", "Saturday", "Субота"),
        chrono::Weekday::Sun => ("Воскресенье", "Sunday", "Нядзеля"),
    };
    pick3(t, ru, en, be)
}

/// Month name in genitive for ru/be ("30 октября"), nominative for en.
pub fn month_name(t: &T, m: u32) -> &'static str {
    let (ru, en, be) = match m {
        1 => ("января", "January", "студзеня"),
        2 => ("февраля", "February", "лютага"),
        3 => ("марта", "March", "сакавіка"),
        4 => ("апреля", "April", "красавіка"),
        5 => ("мая", "May", "мая"),
        6 => ("июня", "June", "чэрвеня"),
        7 => ("июля", "July", "ліпеня"),
        8 => ("августа", "August", "жніўня"),
        9 => ("сентября", "September", "верасня"),
        10 => ("октября", "October", "кастрычніка"),
        11 => ("ноября", "November", "лістапада"),
        _ => ("декабря", "December", "снежня"),
    };
    pick3(t, ru, en, be)
}

/// "Четверг, 30 октября" / "Thursday, October 30".
fn full_date(t: &T, d: NaiveDate) -> String {
    let (wd, mname, day) = (weekday_full(t, d), month_name(t, d.month()), d.day());
    match t.0 {
        L::En => format!("{wd}, {mname} {day}"),
        _ => format!("{wd}, {day} {mname}"),
    }
}

/// Week overview (Monday–Sunday). `today` is a parameter so the 📍 marker
/// follows the tutor's wall clock, not the machine the code runs on.
pub fn week_message(t: &T, start: NaiveDate, occs: &[Occ], tz: chrono_tz::Tz, fields: &[String], today: NaiveDate) -> String {
    let mut s = String::from("<b>🗓 ");
    s.push_str(t.week());
    s.push_str("</b>\n<blockquote>");
    s.push_str(&day_stats(t, occs));
    s.push_str("</blockquote>\n");
    for i in 0..7 {
        let d = start + Duration::days(i);
        let day: Vec<&Occ> = occs.iter().filter(|o| o.start_utc.with_timezone(&tz).date_naive() == d).collect();
        let mark = if d == today { "📍 " } else { "" };
        if day.is_empty() {
            s.push_str(&format!(
                "\n<b>{mark}▸ {} · {} {}</b> — {}\n",
                weekday_name(t, d), d.day(), month_name(t, d.month()), t.day_free(),
            ));
            continue;
        }
        s.push_str(&format!("\n<b>{mark}▸ {} · {} {}</b>\n\n", weekday_name(t, d), d.day(), month_name(t, d.month())));
        for o in day {
            s.push_str(&lesson_card(t, o, tz, fields));
            s.push_str("\n\n");
        }
    }
    s.trim_end().to_string()
}

pub fn evening_summary(t: &T, occs: &[Occ], fields: &[String], now: DateTime<Utc>) -> String {
    let done = occs.iter().filter(|o| o.status == "completed").count();
    let noshow = occs.iter().filter(|o| o.status == "no_show").count();
    let cancelled = occs.iter().filter(|o| o.status == "cancelled").count();
    let unpaid: Vec<&Occ> = occs.iter().filter(|o| (o.status == "completed" || o.status == "no_show") && o.payment_status == "unpaid" && o.cost > 0.0).collect();
    let mut s = format!(
        "<b>{}</b>\n<blockquote>✅ {} · ❌ {} · 🚫 {}</blockquote>\n",
        t.evening_digest(), done, noshow, cancelled,
    );
    if !unpaid.is_empty() {
        s.push_str(&format!("\n<b>{}</b>\n", t.unpaid_label()));
        for o in unpaid {
            s.push_str(&format!("• {}{}\n", esc(&o.name), if fields.iter().any(|f| f == "cost") && o.cost > 0.0 { format!(" — {} {}", o.cost, esc(&o.currency)) } else { String::new() }));
        }
    }
    let unmarked = occs
        .iter()
        .filter(|o| o.status == "scheduled" && o.start_utc + Duration::minutes(o.duration_minutes) <= now)
        .count() as i64;
    if unmarked > 0 {
        s.push_str(&format!("
{}", t.unmarked_line(unmarked)));
    }
    s
}

/// Count of ended-but-unmarked lessons — the host uses it to decide
/// whether the evening digest gets the action buttons attached.
pub fn unmarked_count(occs: &[Occ], now: DateTime<Utc>) -> usize {
    occs.iter()
        .filter(|o| o.status == "scheduled" && o.start_utc + Duration::minutes(o.duration_minutes) <= now)
        .count()
}

// ---------- month stats ----------

/// Numbers of the month-summary card, aggregated by the host.
pub struct MonthStats {
    pub done: i64,
    pub students: i64,
    /// Accrued over completed/no-show lessons, one sum per currency.
    pub earned: Vec<(String, f64)>,
    /// Still scheduled this month, one sum per currency.
    pub expected: Vec<(String, f64)>,
    /// Live debt totals per currency (archived excluded by the host).
    pub debt: Vec<(String, f64)>,
}

fn sums_line(parts: &mut Vec<String>, label: &str, sums: &[(String, f64)]) {
    if sums.is_empty() {
        return;
    }
    let joined = sums
        .iter()
        .map(|(cur, v)| format!("{} {}", v, esc(cur)))
        .collect::<Vec<_>>()
        .join(" + ");
    parts.push(format!("{label}: {joined}"));
}

/// «📊 Статистика» — the month at a glance: how many lessons happened,
/// what they amount to, what is still ahead and what is owed. Quiet when
/// the month has not started yielding numbers yet.
pub fn stats_message(t: &T, month: &str, st: &MonthStats) -> String {
    let head = format!("<b>{} · {}</b>", t.stats(), month);
    if st.done == 0 && st.earned.is_empty() && st.expected.is_empty() {
        return format!("{head}
{}", t.st_empty());
    }
    let mut lines: Vec<String> = vec![t.st_done_line(st.done), t.st_students_line(st.students)];
    sums_line(&mut lines, t.st_earned(), &st.earned);
    sums_line(&mut lines, t.st_expected(), &st.expected);
    sums_line(&mut lines, t.st_debt(), &st.debt);
    format!("{head}
{}", lines.join("
"))
}

// ---------- debts ----------

/// One unpaid lesson aggregated into the debts list. `ref_id` lets the
/// message offer a one-tap «оплачено» per debt row; `day_label` is the
/// preformatted lesson date shown on the button.
pub struct DebtItem {
    pub student_name: String,
    pub cost: f64,
    pub currency: String,
    pub ref_id: i64,
    pub day_label: String,
}

/// Clickable debtors: one «💰 дата · имя · сумма» button per unpaid lesson —
/// the mark lands straight from the list, no card detour needed.
pub fn debts_markup(_t: &T, items: &[DebtItem]) -> Option<Value> {
    let mut rows: Vec<Value> = Vec::new();
    for d in items.iter().take(12) {
        rows.push(json!([{
            "text": format!("💰 {} · {} · {} {}", d.day_label, d.student_name, d.cost, d.currency),
            "callback_data": format!(r#"{{"a":"p","r":{},"k":"b"}}"#, d.ref_id),
            "style": "success",
        }]));
    }
    if rows.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": rows }))
    }
}

/// Exactly the Finance → Debts list, grouped per student and currency.
pub fn debts_message(t: &T, items: &[DebtItem]) -> String {
    let mut grouped: std::collections::BTreeMap<(String, String), (i64, f64)> = std::collections::BTreeMap::new();
    for d in items {
        let e = grouped.entry((d.student_name.clone(), d.currency.clone())).or_insert((0, 0.0));
        e.0 += 1;
        e.1 += d.cost;
    }
    let rows: Vec<(String, i64, f64, String)> = grouped
        .into_iter()
        .map(|((name, cur), (n, sum))| (name, n, sum, cur))
        .collect();
    if rows.is_empty() {
        return t.no_debts().to_string();
    }
    // Group currency rows by student, preserving the query's name order.
    type CurrencyDebt = (i64, f64, String);
    let mut students: Vec<(String, Vec<CurrencyDebt>)> = Vec::new();
    for (name, n, sum, cur) in rows {
        match students.iter_mut().find(|(sn, _)| *sn == name) {
            Some((_, v)) => v.push((n, sum, cur)),
            None => students.push((name, vec![(n, sum, cur)])),
        }
    }
    let join_amounts = |amounts: &[(String, f64)]| -> String {
        amounts
            .iter()
            .map(|(cur, sum)| format!("{} {}", sum, esc(cur)))
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let mut s = format!("<b>{}</b>\n", t.debts());
    let mut grand: Vec<(String, f64)> = Vec::new();
    for (name, items) in &students {
        s.push_str(&format!("\n<b>{}</b>\n<pre>", esc(name)));
        let counts: Vec<String> = items.iter().map(|(n, _, _)| t.lessons_count(*n)).collect();
        let cw = counts.iter().map(|c| c.chars().count()).max().unwrap_or(0);
        let amounts: Vec<String> = items.iter().map(|(_, sum, cur)| format!("{} {}", sum, esc(cur))).collect();
        let aw = amounts.iter().map(|a| a.chars().count()).max().unwrap_or(0);
        let mut per_student: Vec<(String, f64)> = Vec::new();
        for (i, (_, sum, cur)) in items.iter().enumerate() {
            s.push_str(&format!("\n {:<cw$}  {:>aw$}", counts[i], amounts[i]));
            for acc in [&mut per_student, &mut grand] {
                match acc.iter_mut().find(|(c, _)| c == cur) {
                    Some((_, v)) => *v += sum,
                    None => acc.push((cur.clone(), *sum)),
                }
            }
        }
        s.push_str("</pre>\n");
        s.push_str(&format!("<b>{}: {}</b>\n", t.total_label(), join_amounts(&per_student)));
    }
    s.push_str(&format!("\n<b>{}: {}</b>", t.grand_total(), join_amounts(&grand)));
    s
}

// ---------- action result ----------

/// The lesson row data `result_text` needs, as stored in `lessons`.
pub struct LessonSnapshot {
    pub start_at: String,
    pub duration_minutes: i64,
    pub subject: String,
}

/// Final state a reminder message collapses to after an inline action:
/// bold status line plus a compact `HH:MM–HH:MM · Name · Subject` card.
pub fn result_text(t: &T, name: &str, action: &str, lesson: Option<&LessonSnapshot>, tz: chrono_tz::Tz) -> String {
    let label = match action {
        "completed" => t.done(),
        "no_show" => t.no_show(),
        "paid" => t.paid(),
        _ => t.cancelled_done(),
    };
    let mut card = format!("<b>{label}</b>\n<b>{}</b>", esc(name));
    if let Some(l) = lesson {
        if let Ok(st) = l.start_at.parse::<DateTime<Utc>>() {
            let s = st.with_timezone(&tz);
            let e = s + Duration::minutes(l.duration_minutes);
            card = format!(
                "<b>{label}</b>\n<code>{}–{}</code> · <b>{}</b>",
                s.format("%H:%M"),
                e.format("%H:%M"),
                esc(name),
            );
            if !l.subject.is_empty() {
                card.push_str(&format!("\n{}", esc(&l.subject)));
            }
        }
    }
    card
}

/// Самодостаточная карточка подтверждения отмены: статичный текст
/// (без «через N минут» — карточка может перерисовываться когда угодно)
/// и цветные кнопки «Да, отменить» / «Назад». `origin` — откуда открыли
/// ("d" список дня, "b" должники, "v" карточка, "" напоминание): «назад»
/// ведёт туда, а «да» рисует его после действия.
pub fn cancel_confirm(t: &T, o: &Occ, tz: chrono_tz::Tz, ref_id: i64, origin: &str) -> (String, Value) {
    let s = o.start_utc.with_timezone(&tz);
    let e = s + Duration::minutes(o.duration_minutes);
    let text = format!(
        "<b>{}</b>
<code>{}–{}</code> · <b>{}</b>",
        t.confirm_cancel(),
        s.format("%H:%M"),
        e.format("%H:%M"),
        esc(&o.name),
    );
    let k = if origin.is_empty() { String::new() } else { format!(r#", "k":"{origin}""#) };
    // «Назад» из подтверждения: карточка переоткрывается («v» повторно
    // рисует её со свежим состоянием), из напоминания — «b» как раньше.
    let back_a = if origin.is_empty() { "b" } else { "v" };
    let markup = json!({ "inline_keyboard": [[
        { "text": t.yes(), "callback_data": format!(r#"{{"a":"X","r":{ref_id}{k}}}"#), "style": "danger" },
        { "text": t.back(), "callback_data": format!(r#"{{"a":"{back_a}","r":{ref_id}{k}}}"#), "style": "primary" },
    ]]});
    (text, markup)
}

pub fn reminder_text(t: &T, o: &Occ, tz: chrono_tz::Tz, fields: &[String], minutes_before: i64) -> String {
    format!(
        "<b>🔔 {}</b>\n{}",
        t.reminder_title(minutes_before / 60, minutes_before % 60),
        lesson_card(t, o, tz, fields),
    )
}

/// Строка домашки для семейного контура (ученик и родитель).
pub struct FamHw {
    pub id: String,
    pub text: String,
    /// Короткая дата срока (dd.mm) или None.
    pub due: Option<String>,
    /// Ученик уже отметил «выполнил».
    pub done: bool,
    /// Результат проверки репетитора (not_done|partial|with_errors|done).
    pub result: Option<String>,
}

/// «📚 Домашка»: активные задания со сроками и кнопками «✅ Выполнил»
/// (callback `fam:hw:done:<id>`), под ними — проверенные с результатом.
/// Родитель видит тот же текст, но без кнопок — отмечает ученик.
pub fn fam_hw_message(t: &T, items: &[FamHw], can_mark: bool) -> (String, Option<Value>) {
    if items.is_empty() {
        return (t.fam_hw_empty().to_string(), None);
    }
    let mut s = format!("<b>{}</b>\n", t.fam_hw_title());
    let mut rows: Vec<Value> = Vec::new();
    for (i, hw) in items.iter().enumerate() {
        s.push_str(&format!("{}. {}", i + 1, hw.text));
        if let Some(d) = &hw.due {
            s.push_str(&format!("  · {}", t.fam_hw_due(d)));
        }
        if let Some(r) = &hw.result {
            let label = t.fam_hw_result(r);
            if !label.is_empty() {
                s.push_str(&format!("\n   {} {}", t.fam_hw_checked(), label));
            }
        } else if hw.done {
            s.push_str(&format!("\n   {}", t.fam_hw_marked()));
        }
        s.push('\n');
        if can_mark && !hw.done && hw.result.is_none() {
            let short: String = hw.text.chars().take(24).collect();
            rows.push(json!([{
                "text": format!("{} {}", t.fam_hw_done_btn(), short),
                "callback_data": format!("fam:hw:done:{}", hw.id),
            }]));
        }
    }
    let markup = if rows.is_empty() {
        None
    } else {
        Some(json!({ "inline_keyboard": rows }))
    };
    (s, markup)
}

/// Строка отзыва для семейного контура.
pub struct FamReview {
    /// Дата занятия (dd.mm).
    pub date: String,
    pub mood: Option<String>,
    pub phrase: Option<String>,
    pub text: Option<String>,
}

/// «⭐ Отзывы»: последние отзывы, видимые роли — дата, настроение,
/// фраза, текст. Видимость отфильтрована ещё на стороне запроса.
pub fn fam_reviews_message(t: &T, items: &[FamReview]) -> String {
    if items.is_empty() {
        return t.fam_reviews_empty().to_string();
    }
    let mut s = format!("<b>{}</b>\n", t.fam_reviews_title());
    for r in items {
        s.push_str(&format!("\n<b>{}</b>", r.date));
        if let Some(m) = &r.mood {
            let label = t.fam_mood(m);
            if !label.is_empty() {
                s.push_str(&format!(" · {label}"));
            }
        }
        if let Some(p) = &r.phrase {
            if !p.is_empty() {
                s.push_str(&format!("\n{p}"));
            }
        }
        if let Some(txt) = &r.text {
            if !txt.is_empty() {
                s.push_str(&format!("\n{txt}"));
            }
        }
        s.push('\n');
    }
    s
}

/// «💳 Оплаты» для родителя: текущий долг и/или остаток предоплаты.
/// `debt` — (сумма, валюта) по неоплаченным занятиям ученика,
/// `debt_lessons` — их число; `prepaid` — остаток оплаченных вперёд.
pub fn fam_pay_message(t: &T, debt: &[(f64, String)], debt_lessons: i64, prepaid: i64) -> String {
    if debt.is_empty() && prepaid <= 0 {
        return format!("{}\n{}", t.fam_pay_title(), t.fam_pay_clean());
    }
    let mut s = format!("<b>{}</b>\n", t.fam_pay_title());
    if !debt.is_empty() {
        let sums = debt
            .iter()
            .map(|(v, c)| format!("{} {}", v, c))
            .collect::<Vec<_>>()
            .join(" + ");
        s.push_str(&format!("\n{}\n", t.fam_pay_debt(&sums, debt_lessons)));
    }
    if prepaid > 0 {
        s.push_str(&format!("\n{}\n", t.fam_pay_prepaid(prepaid)));
    }
    s
}

/// Семейное напоминание: заголовок «через N» + строка занятия и ссылка.
/// Без цен, предметов и имён — семье чужие регалии не нужны.
pub fn fam_reminder_text(t: &T, o: &Occ, tz: chrono_tz::Tz, minutes_before: i64) -> String {
    let local = o.start_utc.with_timezone(&tz);
    let mut s = format!(
        "<b>🔔 {}</b>\n{} ({}) {} — {}",
        t.reminder_title(minutes_before / 60, minutes_before % 60),
        local.format("%d.%m"),
        weekday_name(t, local.date_naive()),
        local.format("%H:%M"),
        t.fam_min(o.duration_minutes),
    );
    if let Some(link) = &o.link {
        if !link.is_empty() {
            s.push_str(&format!("\n🔗 {link}"));
        }
    }
    s
}
