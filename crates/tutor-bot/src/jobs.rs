//! Scheduled sending: lesson reminders (+ catch-up) and the morning digest —
//! the "what and when" logic, parameterized over storage so the desktop app
//! and the sync host share one implementation.
//!
//! ## Deduplication schema (`telegram_sent` / `telegram_refs`)
//!
//! `telegram_sent(key TEXT PRIMARY KEY, sent_at TEXT NOT NULL)` — one row per
//! already-handled send key; rows older than 14 days are pruned at startup.
//! Keys in use:
//! - `rem:{occurrence_id}:{start_rfc3339}:{offset_minutes}` — a lesson
//!   reminder for this occurrence at this offset. The occurrence id already
//!   pins the slot (`row` or `series@YYYYMMDD`), so reschedules of the row
//!   produce a new key only when the start instant changes.
//! - `digest:{yyyymmdd}:{HH:MM}` — the morning digest of that local date for
//!   that configured time (a time change re-sends the digest once — the same
//!   behavior the desktop bot has always had).
//!
//! Send-marking semantics are mark-first: `sent_mark` inserts the key BEFORE
//! the send is attempted, so a failed send is never retried within the key's
//! lifetime. This mirrors the legacy desktop behavior exactly — changing it
//! is a deliberate product decision, not a refactor detail.
//!
//! `telegram_refs(id INTEGER PRIMARY KEY AUTOINCREMENT, lesson_key TEXT
//! NOT NULL, created_at TEXT NOT NULL)` — numeric handles for lesson
//! occurrence ids, because Telegram callback_data is limited to 64 bytes.
//! Looked up-or-minted per occurrence (stable while the row lives), pruned
//! after 30 days; a pruned ref simply never resolves again, so old buttons
//! answer with "?".

use crate::api::Bot;
use crate::messages;
use crate::texts;
use chrono::{Duration, NaiveDate, Timelike, Utc};
use tutor_core::Occ;

/// Everything the scheduled jobs need from their host. The desktop app
/// implements this over its local SQLite; the sync host implements it over
/// the tutor's server database. All methods are synchronous — callers hold
/// no lock across `.await` points.
pub trait JobsStore {
    fn setting(&self, key: &str) -> Option<String>;
    /// Chat id of the linked owner; jobs are silent until linking happens.
    fn owner_chat(&self) -> Option<i64>;
    /// INSERT OR IGNORE the dedup key; true = first time (caller sends).
    fn sent_mark(&self, key: &str) -> Result<bool, String>;
    /// Occurrences with local dates in `[from, to]`, expansion as in the app.
    fn occurrences(&self, tz: chrono_tz::Tz, from: NaiveDate, to: NaiveDate) -> Result<Vec<Occ>, String>;
    /// Numeric callback handle for an occurrence id (see module docs).
    fn create_ref(&self, occ_id: &str) -> i64;
}

/// Quiet hours: `from`/`to` are hours, equal bounds mean off. Handles both
/// overnight (23→7) and same-day (13→15) intervals.
pub fn quiet_hours_active(hour: u32, from: u32, to: u32) -> bool {
    if from == to {
        return false;
    }
    if from < to {
        hour >= from && hour < to
    } else {
        hour >= from || hour < to
    }
}

fn quiet_now(store: &impl JobsStore, tz: chrono_tz::Tz) -> bool {
    let h = Utc::now().with_timezone(&tz).time().hour();
    let from: u32 = store.setting("tg_quiet_from").and_then(|v| v.parse().ok()).unwrap_or(23);
    let to: u32 = store.setting("tg_quiet_to").and_then(|v| v.parse().ok()).unwrap_or(7);
    quiet_hours_active(h, from, to)
}

/// One jobs tick: due reminders, then the morning digest if its window is
/// open. `tz` is the tutor's wall-clock zone — on the desktop it comes from
/// the `timezone` setting, on the sync host from the tutor profile.
///
/// The store is taken by value on purpose: the async future then *owns* it,
/// so `Send` suffices for the host's implementation (rusqlite connections
/// are `Send` but not `Sync`, which rules out holding `&store` across
/// `.await` points).
pub async fn tick<S: JobsStore>(bot: &Bot, store: S, tz: chrono_tz::Tz) -> Result<(), String> {
    let Some(chat) = store.owner_chat() else { return Ok(()) };
    let t = texts::T(texts::lang(&store.setting("language").unwrap_or_else(|| "ru".into())));
    let fields = messages::parse_fields(store.setting("tg_fields"));
    let offs = messages::parse_offsets(store.setting("tg_offsets"));

    // ---------- reminders ----------
    let now = Utc::now();
    let from = now.with_timezone(&tz).date_naive();
    let to = from + Duration::days(2);
    let occs = store.occurrences(tz, from, to)?;
    for o in &occs {
        if o.status != "scheduled" { continue; }
        for m in &offs {
            let remind_at = o.start_utc - Duration::minutes(*m);
            if now < remind_at { continue; }
            // Send at the due moment, or catch up if the app was off and the
            // lesson is still >5 minutes away.
            if o.start_utc - now < Duration::minutes(5) { continue; }
            let key = format!("rem:{}:{}:{}", o.id, o.start, m);
            if !store.sent_mark(&key)? { continue; }
            let markup = Some(messages::actions_markup(&t, store.create_ref(&o.id)));
            let text = messages::reminder_text(&t, o, tz, &fields, *m);
            let _ = bot.send(chat, &text, markup, false).await;
        }
    }

    // ---------- morning digest (tg_digest_time "HH:MM", "" = off; quiet hours apply) ----------
    let local = now.with_timezone(&tz);
    let digest_cfg = store.setting("tg_digest_time").unwrap_or_else(|| "09:00".into());
    let digest_start = digest_cfg
        .split_once(':')
        .and_then(|(h, m)| h.parse::<i64>().ok().zip(m.parse::<i64>().ok()))
        .map(|(h, m)| h * 60 + m);
    if let Some(start) = digest_start {
        // Minutes elapsed since the configured time — a 30-min window that
        // also wraps correctly across midnight.
        let elapsed = ((local.hour() as i64 * 60 + local.minute() as i64) - start).rem_euclid(1440);
        if elapsed < 30 && !quiet_now(&store, tz) {
            let key = format!("digest:{}:{}", local.date_naive().format("%Y%m%d"), digest_cfg);
            if store.sent_mark(&key)? {
                let today = local.date_naive();
                let occs = store.occurrences(tz, today, today)?;
                let msg = if occs.is_empty() {
                    t.free_day().to_string()
                } else {
                    messages::day_message(&t, today, &occs, tz, &fields, t.morning_digest())
                };
                let _ = bot.send(chat, &msg, Some(messages::reply_keyboard(&t)), true).await;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_overnight() {
        // 23→7: quiet at 23, 3, 6 — not at 22, 7, 12.
        assert!(quiet_hours_active(23, 23, 7));
        assert!(quiet_hours_active(3, 23, 7));
        assert!(!quiet_hours_active(22, 23, 7));
        assert!(!quiet_hours_active(7, 23, 7));
        assert!(!quiet_hours_active(12, 23, 7));
    }

    #[test]
    fn quiet_hours_same_day_and_off() {
        assert!(quiet_hours_active(14, 13, 15));
        assert!(!quiet_hours_active(15, 13, 15));
        assert!(!quiet_hours_active(12, 13, 15));
        // Equal bounds: quiet hours disabled.
        assert!(!quiet_hours_active(13, 13, 13));
    }
}
