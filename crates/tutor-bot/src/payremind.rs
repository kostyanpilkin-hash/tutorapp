//! Payment-reminder automation: pure decisions about which rules fire at a
//! given instant. The host supplies rows and sends; everything here is
//! testable without a clock, a database or Telegram.
//!
//! Semantics, fixed in the design grill:
//! - `after_lesson`: one shot per lesson, ever — no repeats. The trigger is
//!   the lesson end + N hours; a 24-hour recency guard keeps the rule honest:
//!   a lesson unpaid for weeks is plain debt (manual/weekly territory), not
//!   «after the lesson». The guard also prevents a burst of ancient reminders
//!   the moment the rule is switched on.
//! - `weekly`/`monthly`: fire on the rule's day inside the global time window
//!   (30 minutes, like the morning digest) — but only while debt is alive.
//!   Paid-up means silence; nobody is reminded about not owing anything.
//! - Monthly day clamps to the month's end: the 31st in February is the 28th
//!   (or 29th) — the user means «end of month», not «skip short months».

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};

/// The window after the configured time in which a scheduled reminder
/// still fires — mirrors the morning digest.
pub const WINDOW_MINUTES: i64 = 30;

/// How long past its trigger moment an after-lesson reminder stays eligible.
pub const RECENCY_HOURS: i64 = 24;

pub fn after_lesson_due(end: DateTime<Utc>, hours: i64, now: DateTime<Utc>) -> bool {
    let trigger = end + Duration::hours(hours);
    now >= trigger && now < trigger + Duration::hours(RECENCY_HOURS)
}

/// Minutes elapsed since `HH:MM` today, wrapping midnight correctly —
/// the same arithmetic the digest window uses.
pub fn minutes_since_time(local_hour: i64, local_minute: i64, cfg: &str) -> Option<i64> {
    let start = cfg
        .split_once(':')
        .and_then(|(h, m)| h.parse::<i64>().ok().zip(m.parse::<i64>().ok()))
        .map(|(h, m)| h * 60 + m)?;
    Some(((local_hour * 60 + local_minute) - start).rem_euclid(1440))
}

/// True inside the 30-minute window after the configured time.
pub fn window_open(local_hour: i64, local_minute: i64, cfg: &str) -> bool {
    minutes_since_time(local_hour, local_minute, cfg).map(|e| e < WINDOW_MINUTES).unwrap_or(false)
}

/// ISO weekday convention shared with the app's validation: 1 = Monday … 7 = Sunday.
pub fn weekly_fires(rule_weekday: i64, date: NaiveDate) -> bool {
    date.weekday().num_days_from_monday() as i64 + 1 == rule_weekday
}

/// The day-of-month on which a monthly rule fires in the given month:
/// the configured day clamped to the month's length.
pub fn monthly_fire_day(month_day: i64, year: i32, month: u32) -> u32 {
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    };
    (month_day as u32).min(last)
}

pub fn monthly_fires(month_day: i64, date: NaiveDate) -> bool {
    date.day() == monthly_fire_day(month_day, date.year(), date.month())
}

/// Total debt of the entries per currency, rendered for the `{сумма}`
/// substitution: «90 BYN» or «90 BYN + 50 USD», trailing zeros dropped,
/// currencies sorted for determinism.
pub fn render_amounts(entries: &[crate::jobs::PayDebtEntry]) -> String {
    let mut by_currency: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for e in entries {
        *by_currency.entry(e.currency.clone()).or_insert(0.0) += e.cost;
    }
    by_currency
        .into_iter()
        .filter(|(_, sum)| *sum > 0.0)
        .map(|(cur, sum)| format!("{} {}", sum, cur))
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Render the template body with substitutions — the canonical implementation
/// shared by the manual button, the jobs and (later) the sync host.
pub fn render_template(template: &str, name: &str, amount: &str, count: i64) -> String {
    template
        .replace("{имя}", name)
        .replace("{сумма}", amount)
        .replace("{занятия}", &count.to_string())
}

/// HTML-safe rendering for bot messages: values escaped, body trusted
/// (the tutor wrote it for their own bot).
pub fn render_template_html(template: &str, name: &str, amount: &str, count: i64) -> String {
    render_template(template, &crate::api::esc(name), &crate::api::esc(amount), count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn after_lesson_trigger_moment() {
        let end = utc(2026, 1, 15, 18, 0);
        // N=0: right at the end, still inside the guard.
        assert!(after_lesson_due(end, 0, utc(2026, 1, 15, 18, 30)));
        // N=24: not yet at +12h, due at +25h.
        assert!(!after_lesson_due(end, 24, utc(2026, 1, 16, 6, 0)));
        assert!(after_lesson_due(end, 24, utc(2026, 1, 16, 19, 0)));
    }

    #[test]
    fn after_lesson_recency_guard() {
        let end = utc(2026, 1, 15, 18, 0);
        // Trigger at +24h = Jan 16 18:00, guard closes Jan 17 18:00.
        assert!(after_lesson_due(end, 24, utc(2026, 1, 17, 17, 0)));
        assert!(!after_lesson_due(end, 24, utc(2026, 1, 17, 18, 0)));
        assert!(!after_lesson_due(end, 24, utc(2026, 1, 25, 18, 0)));
    }

    #[test]
    fn window_opens_for_thirty_minutes() {
        assert!(window_open(18, 0, "18:00"));
        assert!(window_open(18, 29, "18:00"));
        assert!(!window_open(18, 30, "18:00"));
        assert!(!window_open(17, 59, "18:00"));
    }

    #[test]
    fn window_wraps_midnight() {
        // 23:50 configured — the window covers past-midnight minutes.
        assert!(window_open(23, 55, "23:50"));
        assert!(window_open(0, 10, "23:50"));
        assert!(!window_open(0, 20, "23:50"));
    }

    #[test]
    fn weekly_matches_iso_weekday() {
        let friday = NaiveDate::from_ymd_opt(2026, 1, 16).unwrap(); // a Friday
        assert_eq!(friday.weekday().num_days_from_monday(), 4);
        assert!(weekly_fires(5, friday));
        assert!(!weekly_fires(4, friday));
    }

    #[test]
    fn monthly_clamps_to_short_months() {
        assert_eq!(monthly_fire_day(31, 2026, 2), 28); // 2026 not leap
        assert_eq!(monthly_fire_day(31, 2024, 2), 29); // 2024 leap
        assert_eq!(monthly_fire_day(31, 2026, 4), 30);
        assert_eq!(monthly_fire_day(31, 2026, 1), 31);
        assert_eq!(monthly_fire_day(15, 2026, 2), 15);
    }

    #[test]
    fn monthly_fires_on_clamped_day() {
        let feb28 = NaiveDate::from_ymd_opt(2026, 2, 28).unwrap();
        assert!(monthly_fires(31, feb28));
        assert!(!monthly_fires(31, NaiveDate::from_ymd_opt(2026, 2, 27).unwrap()));
    }

    #[test]
    fn template_substitutes_all() {
        let got = render_template("Здравствуйте, {имя}! Занятий: {занятия}, сумма {сумма}.", "Иван", "90 BYN", 3);
        assert_eq!(got, "Здравствуйте, Иван! Занятий: 3, сумма 90 BYN.");
    }

    #[test]
    fn template_html_escapes_values() {
        let got = render_template_html("{имя} — {сумма}", "A<b> & \"q\"", "90 BYN", 1);
        assert_eq!(got, "A&lt;b&gt; &amp; &quot;q&quot; — 90 BYN");
    }
}
