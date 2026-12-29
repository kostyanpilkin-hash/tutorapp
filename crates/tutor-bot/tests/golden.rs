//! Golden tests: freeze the exact HTML/markup formats of bot messages
//! (migrated from the pre-extraction desktop versions — behavior pinned
//! byte-for-byte). Inputs are plain data, outputs must not drift.

use chrono::{Duration, NaiveDate};
use serde_json::json;
use tutor_bot::messages::{
    actions_markup, after_done_markup, day_actions_markup, day_message, debts_message,
    digest_homework_line, hw_confirmation, hw_due_markup, hw_text_markup, lesson_card,
    reminder_text, result_text, review_confirmation, review_student_markup, review_text_markup,
    settings_markup, stats_message, week_message, DebtItem, LessonSnapshot, MonthStats,
};
use tutor_bot::texts::{lang, T};
use tutor_core::{expand, LessonRow, Occ};

fn tz() -> chrono_tz::Tz {
    "Europe/Minsk".parse().unwrap()
}

fn t_ru() -> T {
    T(lang("ru"))
}

/// (id, start_at, name, subject, dur, status, cost, currency, pay, link, rrule)
type FixtureRow = (
    i64,
    &'static str,
    &'static str,
    &'static str,
    i64,
    &'static str,
    f64,
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
);

/// Real lessons rows → expanded via the actual series engine, filtered to
/// the wanted local dates.
fn occs_at(rows: &[FixtureRow], dates: &[&str]) -> Vec<Occ> {
    let lesson_rows: Vec<LessonRow> = rows
        .iter()
        .map(
            |(id, start_at, name, subject, dur, status, cost, currency, pay, link, rrule)| {
                LessonRow {
                    id: id.to_string(),
                    name: name.to_string(),
                    start: start_at.to_string(),
                    dur: *dur,
                    status: status.to_string(),
                    pay: pay.to_string(),
                    color: None,
                    rule: if rrule.is_empty() {
                        None
                    } else {
                        Some(rrule.to_string())
                    },
                    parent: None,
                    idate: None,
                    subject: subject.to_string(),
                    link: link.map(|s| s.to_string()),
                    notes: None,
                    cost: *cost,
                    currency: currency.to_string(),
                    updated: "2024-10-01T00:00:00Z".to_string(),
                    created: "2024-10-01T00:00:00Z".to_string(),
                }
            },
        )
        .collect();
    let all = expand(
        &lesson_rows,
        tz(),
        NaiveDate::from_ymd_opt(2024, 10, 28).unwrap(),
        NaiveDate::from_ymd_opt(2024, 11, 4).unwrap(),
    );
    let mut out: Vec<Occ> = all
        .into_iter()
        .filter(|o| {
            let local = o.start_utc.with_timezone(&tz()).date_naive();
            dates
                .iter()
                .any(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap() == local)
        })
        .collect();
    out.sort_by_key(|o| o.start_utc);
    out
}

fn oct30_lessons() -> Vec<Occ> {
    occs_at(
        &[
            (
                1,
                "2024-10-30T07:00:00Z",
                "Иван",
                "Математика",
                90,
                "scheduled",
                30.0,
                "BYN",
                "unpaid",
                Some("https://zoom.us/j/123"),
                "",
            ),
            (
                2,
                "2024-10-30T09:30:00Z",
                "Мария",
                "Английский",
                60,
                "scheduled",
                25.0,
                "BYN",
                "paid",
                None,
                "",
            ),
        ],
        &["2024-10-30"],
    )
}

const ALL_FIELDS: [&str; 5] = ["student", "time", "link", "subject", "duration"];

fn fields() -> Vec<String> {
    ALL_FIELDS.iter().map(|s| s.to_string()).collect()
}

#[test]
fn golden_lesson_card() {
    let t = t_ru();
    let occ = &oct30_lessons()[0];
    let got = lesson_card(&t, occ, tz(), &fields());
    let expected = "🕓 <code>10:00–11:30</code> · <b>Иван</b>\nМатематика · 90 мин\n<a href=\"https://zoom.us/j/123\">🔗 Ссылка</a>";
    assert_eq!(got, expected);
}

#[test]
fn golden_day_message() {
    let t = t_ru();
    let occs = oct30_lessons();
    let d = NaiveDate::from_ymd_opt(2024, 10, 30).unwrap();
    let got = day_message(&t, d, &occs, tz(), &fields(), "Сегодня");
    let expected = "<b>📅 Сегодня · Среда, 30 октября</b>\n<blockquote>2 занятия · 0 проведено · 2 впереди · ≈ 55 BYN</blockquote>\n🕓 <code>10:00–11:30</code> · <b>Иван</b>\nМатематика · 90 мин\n<a href=\"https://zoom.us/j/123\">🔗 Ссылка</a>\n\n🕓 <code>12:30–13:30</code> · <b>Мария</b>\nАнглийский · 60 мин";
    assert_eq!(got, expected);
}

#[test]
fn golden_week_message() {
    let t = t_ru();
    let lessons = [
        (
            1,
            "2024-10-30T07:00:00Z",
            "Иван",
            "Математика",
            90,
            "scheduled",
            30.0,
            "BYN",
            "unpaid",
            Some("https://zoom.us/j/123"),
            "",
        ),
        (
            2,
            "2024-10-30T09:30:00Z",
            "Мария",
            "Английский",
            60,
            "scheduled",
            25.0,
            "BYN",
            "paid",
            None,
            "",
        ),
        (
            3,
            "2024-11-01T12:00:00Z",
            "Пётр",
            "Физика",
            60,
            "scheduled",
            20.0,
            "BYN",
            "unpaid",
            None,
            "",
        ),
    ];
    let monday = NaiveDate::from_ymd_opt(2024, 10, 28).unwrap();
    let mut all: Vec<Occ> = Vec::new();
    for d in ["2024-10-30", "2024-11-01"] {
        all.extend(occs_at(&lessons, &[d]));
    }
    // Pin "today" outside the week — the 📍 marker is off in golden output.
    let today = monday - Duration::days(7);
    let got = week_message(&t, monday, &all, tz(), &fields(), today);
    let expected = "<b>🗓 Неделя</b>\n<blockquote>3 занятия · 0 проведено · 3 впереди · ≈ 75 BYN</blockquote>\n\n<b>▸ Пн · 28 октября</b> — свободно\n\n<b>▸ Вт · 29 октября</b> — свободно\n\n<b>▸ Ср · 30 октября</b>\n\n🕓 <code>10:00–11:30</code> · <b>Иван</b>\nМатематика · 90 мин\n<a href=\"https://zoom.us/j/123\">🔗 Ссылка</a>\n\n🕓 <code>12:30–13:30</code> · <b>Мария</b>\nАнглийский · 60 мин\n\n\n<b>▸ Чт · 31 октября</b> — свободно\n\n<b>▸ Пт · 1 ноября</b>\n\n🕓 <code>15:00–16:00</code> · <b>Пётр</b>\nФизика · 60 мин\n\n\n<b>▸ Сб · 2 ноября</b> — свободно\n\n<b>▸ Вс · 3 ноября</b> — свободно";
    assert_eq!(got, expected);
}

#[test]
fn golden_day_message_with_cancelled() {
    let t = t_ru();
    let lessons = [
        (
            1,
            "2024-10-30T07:00:00Z",
            "Иван",
            "Математика",
            90,
            "cancelled",
            30.0,
            "BYN",
            "unpaid",
            Some("https://zoom.us/j/123"),
            "",
        ),
        (
            2,
            "2024-10-30T09:30:00Z",
            "Мария",
            "Английский",
            60,
            "scheduled",
            25.0,
            "BYN",
            "paid",
            None,
            "",
        ),
    ];
    let occs = occs_at(&lessons, &["2024-10-30"]);
    let d = NaiveDate::from_ymd_opt(2024, 10, 30).unwrap();
    let got = day_message(&t, d, &occs, tz(), &fields(), "Сегодня");
    let expected = "<b>📅 Сегодня · Среда, 30 октября</b>\n<blockquote>2 занятия · 0 проведено · 1 впереди · 1 🚫 · ≈ 25 BYN</blockquote>\n🚫 <s><code>10:00–11:30</code> · <b>Иван</b></s>\nМатематика · 90 мин\n<a href=\"https://zoom.us/j/123\">🔗 Ссылка</a>\n\n🕓 <code>12:30–13:30</code> · <b>Мария</b>\nАнглийский · 60 мин";
    assert_eq!(got, expected);
}

#[test]
fn golden_debts_message() {
    let t = t_ru();
    let items = vec![
        DebtItem {
            student_name: "Иван".into(),
            cost: 30.0,
            currency: "BYN".into(),
            ref_id: 1,
            day_label: "28.10".into(),
        },
        DebtItem {
            student_name: "Иван".into(),
            cost: 20.0,
            currency: "BYN".into(),
            ref_id: 2,
            day_label: "30.10".into(),
        },
        DebtItem {
            student_name: "Мария".into(),
            cost: 25.0,
            currency: "BYN".into(),
            ref_id: 3,
            day_label: "30.10".into(),
        },
        DebtItem {
            student_name: "Пётр".into(),
            cost: 15.0,
            currency: "BYN".into(),
            ref_id: 4,
            day_label: "29.10".into(),
        },
    ];
    let got = debts_message(&t, &items);
    let expected = "<b>💸 Должники</b>\n\n<b>Иван</b>\n<pre>\n 2 занятия  50 BYN</pre>\n<b>Итого: 50 BYN</b>\n\n<b>Мария</b>\n<pre>\n 1 занятие  25 BYN</pre>\n<b>Итого: 25 BYN</b>\n\n<b>Пётр</b>\n<pre>\n 1 занятие  15 BYN</pre>\n<b>Итого: 15 BYN</b>\n\n<b>Всего: 90 BYN</b>";
    assert_eq!(got, expected);
}

#[test]
fn golden_settings_markup() {
    let t = t_ru();
    let offsets = vec![30, 60];
    let fields: Vec<String> = ["student", "time", "subject"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let got = settings_markup(&t, &offsets, &fields);
    let expected = json!({
        "inline_keyboard": [
            [{ "text": "Напоминания за:", "callback_data": "noop" }],
            [
                { "text": "⬜ 15 мин", "callback_data": "{\"a\":\"o\",\"v\":15}" },
                { "text": "✅ 30 мин", "callback_data": "{\"a\":\"o\",\"v\":30}" },
                { "text": "✅ 1 ч", "callback_data": "{\"a\":\"o\",\"v\":60}" },
                { "text": "⬜ 2 ч", "callback_data": "{\"a\":\"o\",\"v\":120}" },
                { "text": "⬜ 1 день", "callback_data": "{\"a\":\"o\",\"v\":1440}" },
            ],
            [{ "text": "Поля сообщения:", "callback_data": "noop" }],
            [
                { "text": "✅ Ученик", "callback_data": "{\"a\":\"f\",\"v\":\"student\"}" },
                { "text": "✅ Время", "callback_data": "{\"a\":\"f\",\"v\":\"time\"}" },
                { "text": "⬜ Ссылка", "callback_data": "{\"a\":\"f\",\"v\":\"link\"}" },
                { "text": "✅ Предмет", "callback_data": "{\"a\":\"f\",\"v\":\"subject\"}" },
            ],
            [
                { "text": "⬜ Длительность", "callback_data": "{\"a\":\"f\",\"v\":\"duration\"}" },
                { "text": "⬜ Заметки", "callback_data": "{\"a\":\"f\",\"v\":\"notes\"}" },
                { "text": "⬜ Оплата", "callback_data": "{\"a\":\"f\",\"v\":\"payment\"}" },
                { "text": "⬜ Цена", "callback_data": "{\"a\":\"f\",\"v\":\"cost\"}" },
            ],
        ]
    });
    assert_eq!(got, expected);
}

#[test]
fn golden_actions_markup() {
    let t = t_ru();
    let occs = oct30_lessons();
    // 12:00 UTC — оба занятия дня уже начались: полный набор отметок.
    let after = "2024-10-30T12:00:00Z".parse().unwrap();
    let got = actions_markup(&t, &occs[0], 1, true, after, "");
    let expected = json!({
        "inline_keyboard": [
            [
                { "text": "✅ Проведено", "callback_data": "{\"a\":\"c\",\"r\":1}", "style": "success" },
                { "text": "❌ Не состоялось", "callback_data": "{\"a\":\"n\",\"r\":1}", "style": "danger" },
            ],
            [
                { "text": "💰 Оплачено", "callback_data": "{\"a\":\"p\",\"r\":1}", "style": "success" },
                { "text": "🚫 Отменить", "callback_data": "{\"a\":\"x\",\"r\":1}", "style": "danger" },
                { "text": "📋 Домашка", "callback_data": "{\"a\":\"h\",\"r\":1}" },
            ],
        ]
    });
    assert_eq!(got, expected);

    // Будущее занятие (до начала): только отмена и домашка — отмечать рано.
    let before = "2024-10-30T06:00:00Z".parse().unwrap();
    let got = actions_markup(&t, &occs[0], 1, true, before, "");
    let expected = json!({
        "inline_keyboard": [
            [
                { "text": "🚫 Отменить", "callback_data": "{\"a\":\"x\",\"r\":1}", "style": "danger" },
                { "text": "📋 Домашка", "callback_data": "{\"a\":\"h\",\"r\":1}" },
            ],
        ]
    });
    assert_eq!(got, expected);

    // Групповое занятие: без домашки — 🚫/📋 схлопываются до одной кнопки.
    let got = actions_markup(&t, &occs[0], 1, false, before, "");
    let rows = got["inline_keyboard"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].as_array().unwrap().len(), 1);
    assert_eq!(rows[0][0]["text"], "🚫 Отменить");

    // Завершённое неоплаченное занятие: оплата + домашка + отзыв, origin k=b.
    let mut done = occs[0].clone();
    done.status = "completed".into();
    done.payment_status = "unpaid".into();
    let got = actions_markup(&t, &done, 5, true, after, "b");
    let expected = json!({
        "inline_keyboard": [
            [
                { "text": "💰 Оплачено", "callback_data": "{\"a\":\"p\",\"r\":5,\"k\":\"b\"}", "style": "success" },
                { "text": "📋 Домашка", "callback_data": "{\"a\":\"h\",\"r\":5,\"k\":\"b\"}" },
                { "text": "📝 Отзыв", "callback_data": "{\"a\":\"rv\",\"r\":5,\"k\":\"b\"}" },
            ],
        ]
    });
    assert_eq!(got, expected);

    // Оплаченное: 💰 пропадает.
    done.payment_status = "paid".into();
    let got = actions_markup(&t, &done, 5, true, after, "d");
    let row = &got["inline_keyboard"][0].as_array().unwrap();
    assert_eq!(row.len(), 2);
    assert_eq!(row[0]["text"], "📋 Домашка");
    assert_eq!(row[1]["text"], "📝 Отзыв");

    // Отменённое: действий нет вообще.
    done.status = "cancelled".into();
    let got = actions_markup(&t, &done, 5, true, after, "d");
    assert_eq!(got["inline_keyboard"].as_array().unwrap().len(), 0);
}

#[test]
fn golden_day_actions_markup_content() {
    let occs = oct30_lessons();
    // Host-injected refs: first occurrence → 1, second → 2.
    let mut n = 0i64;
    let markup = day_actions_markup(&occs, tz(), |_| {
        n += 1;
        n
    })
    .unwrap();
    let rows = markup["inline_keyboard"].as_array().unwrap();
    // Один чистый ряд на занятие: кнопка открывает карточку («v»).
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0]["text"], json!("⚡ 10:00 · Иван"));
    assert_eq!(
        rows[0][0]["callback_data"],
        json!(r#"{"a":"v","r":1,"k":"d"}"#)
    );
    assert_eq!(rows[1][0]["text"], json!("⚡ 12:30 · Мария"));
    assert_eq!(
        rows[1][0]["callback_data"],
        json!(r#"{"a":"v","r":2,"k":"d"}"#)
    );
    assert_eq!(rows[0].as_array().unwrap().len(), 1);
}

#[test]
fn golden_debts_markup_clickable() {
    use tutor_bot::messages::debts_markup;
    let t = t_ru();
    let items = vec![
        DebtItem {
            student_name: "Иван".into(),
            cost: 30.0,
            currency: "BYN".into(),
            ref_id: 1,
            day_label: "28.10".into(),
        },
        DebtItem {
            student_name: "Мария".into(),
            cost: 25.0,
            currency: "USD".into(),
            ref_id: 2,
            day_label: "30.10".into(),
        },
    ];
    let got = debts_markup(&t, &items).unwrap();
    let rows = got["inline_keyboard"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0]["text"], json!("💰 28.10 · Иван · 30 BYN"));
    assert_eq!(
        rows[0][0]["callback_data"],
        json!(r#"{"a":"p","r":1,"k":"b"}"#)
    );
    assert_eq!(rows[1][0]["text"], json!("💰 30.10 · Мария · 25 USD"));
    assert!(debts_markup(&t, &[]).is_none());
}

#[test]
fn golden_result_text() {
    let t = t_ru();
    let lesson = LessonSnapshot {
        start_at: "2024-10-30T07:00:00Z".to_string(),
        duration_minutes: 90,
        subject: "Математика".to_string(),
    };
    let got = result_text(&t, "Иван", "completed", Some(&lesson), tz());
    assert_eq!(
        got,
        "<b>✅ Проведено</b>\n<code>10:00–11:30</code> · <b>Иван</b>\nМатематика"
    );
    // Without lesson data (row missing): name-only fallback.
    let got = result_text(&t, "Иван", "completed", None, tz());
    assert_eq!(got, "<b>✅ Проведено</b>\n<b>Иван</b>");
}

#[test]
fn golden_reminder_text() {
    let t = t_ru();
    let occ = &oct30_lessons()[0];
    let got = reminder_text(&t, occ, tz(), &fields(), 60);
    let expected = "<b>🔔 Занятие через 1 час</b>\n🕓 <code>10:00–11:30</code> · <b>Иван</b>\nМатематика · 90 мин\n<a href=\"https://zoom.us/j/123\">🔗 Ссылка</a>";
    assert_eq!(got, expected);
}

#[test]
fn golden_hw_text_markup() {
    let t = t_ru();
    let got = hw_text_markup(&t);
    let expected = json!({
        "inline_keyboard": [
            [{ "text": "🚫 Отменить", "callback_data": "{\"a\":\"hc\"}" }],
        ]
    });
    assert_eq!(got, expected);
}

#[test]
fn golden_hw_due_markup() {
    let t = t_ru();
    let got = hw_due_markup(&t, Some("След. занятие — 25.12"), "+7 дней — 29.12");
    let expected = json!({
        "inline_keyboard": [
            [{ "text": "След. занятие — 25.12", "callback_data": "{\"a\":\"hd\",\"v\":\"next\"}" }],
            [{ "text": "+7 дней — 29.12", "callback_data": "{\"a\":\"hd\",\"v\":\"week\"}" }],
            [{ "text": "Без срока", "callback_data": "{\"a\":\"hd\",\"v\":\"none\"}" }],
            [{ "text": "🚫 Отменить", "callback_data": "{\"a\":\"hc\"}" }],
        ]
    });
    assert_eq!(got, expected);

    // No next lesson known: the next-lesson row disappears entirely.
    let got = hw_due_markup(&t, None, "+7 дней — 29.12");
    assert_eq!(got["inline_keyboard"].as_array().unwrap().len(), 3);
}

#[test]
fn golden_hw_confirmation_escapes_user_text() {
    let t = t_ru();
    // The echoed text is user input in an HTML message: < & > " must be escaped.
    let got = hw_confirmation(&t, "стр. 5 <упр. 1> & \"слова\"");
    assert_eq!(
        got,
        "Домашнее задание задано ✅
стр. 5 &lt;упр. 1&gt; &amp; &quot;слова&quot;"
    );
}

#[test]
fn golden_after_done_markup() {
    let t = t_ru();
    // Single-student lesson: homework + review + nothing.
    let got = after_done_markup(&t, 42, true);
    let expected = json!({
        "inline_keyboard": [
            [
                { "text": "📋 Домашка", "callback_data": "{\"a\":\"h\",\"r\":42}" },
                { "text": "📝 Отзыв", "callback_data": "{\"a\":\"rv\",\"r\":42}" },
                { "text": "Ничего", "callback_data": "{\"a\":\"hn\"}" },
            ],
        ]
    });
    assert_eq!(got, expected);

    // Group lesson: homework stays out — it is single-student only.
    let got = after_done_markup(&t, 42, false);
    let row = &got["inline_keyboard"][0].as_array().unwrap();
    assert_eq!(row.len(), 2);
    assert_eq!(row[0]["text"], "📝 Отзыв");
}

#[test]
fn golden_review_student_markup() {
    let t = t_ru();
    let students = vec![
        ("a1b2c3d4".to_string(), "Иван".to_string()),
        ("e5f6a7b8".to_string(), "Мария".to_string()),
    ];
    let got = review_student_markup(&t, 7, &students);
    let expected = json!({
        "inline_keyboard": [
            [{ "text": "Иван", "callback_data": "{\"a\":\"rs\",\"r\":7,\"v\":\"a1b2c3d4\"}" }],
            [{ "text": "Мария", "callback_data": "{\"a\":\"rs\",\"r\":7,\"v\":\"e5f6a7b8\"}" }],
            [{ "text": "🚫 Отменить", "callback_data": "{\"a\":\"rc\"}" }],
        ]
    });
    assert_eq!(got, expected);
}

#[test]
fn golden_review_text_markup() {
    let t = t_ru();
    let got = review_text_markup(&t);
    let expected = json!({
        "inline_keyboard": [
            [{ "text": "🚫 Отменить", "callback_data": "{\"a\":\"rc\"}" }],
        ]
    });
    assert_eq!(got, expected);
}

#[test]
fn golden_review_confirmation_escapes_user_text() {
    let t = t_ru();
    let got = review_confirmation(&t, "хромает <винительный> & \"падежи\"");
    assert_eq!(
        got,
        "Отзыв сохранён ✅
хромает &lt;винительный&gt; &amp; &quot;падежи&quot;"
    );
}

#[test]
fn digest_line_only_when_count_positive() {
    let t = t_ru();
    assert_eq!(digest_homework_line(&t, 0), None);
    assert_eq!(
        digest_homework_line(&t, 3),
        Some("📋 домашек к проверке сегодня: 3".to_string())
    );
}

#[test]
fn golden_stats_message() {
    let t = t_ru();
    let st = MonthStats {
        done: 12,
        students: 5,
        earned: vec![("BYN".into(), 480.0)],
        expected: vec![("BYN".into(), 160.0)],
        debt: vec![("BYN".into(), 90.0), ("USD".into(), 50.0)],
    };
    let got = stats_message(&t, "октябрь", &st);
    assert!(got.contains("📊 Статистика · октябрь"), "{got}");
    assert!(got.contains("✅ Проведено занятий: 12"), "{got}");
    assert!(got.contains("👤 Учеников занималось: 5"), "{got}");
    assert!(got.contains("Начислено: 480 BYN"), "{got}");
    assert!(got.contains("Впереди до конца месяца: 160 BYN"), "{got}");
    assert!(got.contains("Живой долг: 90 BYN + 50 USD"), "{got}");

    let empty = MonthStats {
        done: 0,
        students: 0,
        earned: vec![],
        expected: vec![],
        debt: vec![],
    };
    assert!(stats_message(&t, "октябрь", &empty).contains("разворачивается"));
}

#[test]
fn golden_evening_unmarked_chase() {
    use tutor_bot::messages::{evening_summary, unmarked_count};
    let t = t_ru();
    // 10:00–11:30 and 12:30–13:30 local (+3 tz): both still «scheduled».
    let occs = oct30_lessons();
    // 15:00 local (12:00 UTC): both lessons have ended unmarked.
    let now = "2024-10-30T12:00:00Z".parse().unwrap();
    assert_eq!(unmarked_count(&occs, now), 2);
    let got = evening_summary(&t, &occs, &fields(), now);
    assert!(got.contains("Без отметки: 2"), "{got}");

    // 11:00 local (08:00 UTC): the first lesson is still going — nothing ended yet.
    let early = "2024-10-30T08:00:00Z".parse().unwrap();
    assert_eq!(unmarked_count(&occs, early), 0);
    assert!(!evening_summary(&t, &occs, &fields(), early).contains("Без отметки"));
}

// Регрессия: rewrite_keyboard не должен мутировать reply-клавиатуру.
// serde_json IndexMut вставляет Null для отсутствующего ключа — из-за этого
// в payload просачивался "inline_keyboard": null и Telegram отвечал 400.
#[test]
fn rewrite_keyboard_leaves_reply_keyboard_untouched() {
    let t = tutor_bot::messages::texts_for(Some("ru".into()));
    let kb = tutor_bot::messages::reply_keyboard(&t);
    let before = kb.clone();
    let mut m = kb;
    tutor_bot::api::rewrite_keyboard(&mut m);
    assert_eq!(m, before, "reply keyboard must pass through unchanged");
    assert!(m.get("inline_keyboard").is_none());
}
