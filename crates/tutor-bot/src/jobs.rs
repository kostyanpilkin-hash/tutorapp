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

/// A student's payment-reminder rule as stored on the student row.
/// Only the automatable modes reach the store — «off»/«manual» never do.
/// Семейная цель напоминаний: привязанный чат ученика/родителя с его
/// набором оффсетов. Пустой offsets = напоминания выключены.
pub struct FamilyTarget {
    pub chat_id: i64,
    pub role: String,
    pub student_id: String,
    pub lang: String,
    pub offsets: Vec<i64>,
}

pub struct PayRule {
    pub student_id: String,
    pub mode: String,
    pub after_hours: i64,
    pub weekday: Option<i64>,
    pub month_day: Option<i64>,
}

/// One unpaid billable lesson row feeding the payment reminders:
/// `end_utc` is start + duration — the after-lesson trigger counts from it.
pub struct PayDebtEntry {
    pub lesson_row: String,
    pub end_utc: chrono::DateTime<Utc>,
    pub cost: f64,
    pub currency: String,
}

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
    /// True when the occurrence has exactly one student — homework actions
    /// exist only for those in T1 (groups are not implemented yet).
    fn single_student(&self, occ: &Occ) -> bool;
    /// Active homework of students having lessons on that local day —
    /// feeds the morning-digest line.
    fn homework_due_count(&self, date: NaiveDate) -> i64;
    /// Students with automatable payment-reminder rules (archived excluded).
    fn pay_rules(&self) -> Vec<PayRule>;
    /// Open billable debt rows of one student, archived rows excluded.
    fn pay_debt(&self, student_id: &str) -> Vec<PayDebtEntry>;
    /// Body of the default payment template — None means no automation.
    fn pay_template(&self) -> Option<String>;
    fn student_name(&self, student_id: &str) -> Option<String>;
    /// Write-action buttons (done/cancel/homework/review) are attached only
    /// when the host can actually perform those writes. The desktop app can;
    /// a read-only host returns false and jobs send plain text instead of
    /// buttons nobody could honor.
    fn write_actions(&self) -> bool {
        true
    }
    /// Семейные чаты с настроенными напоминаниями. На десктопе и хостах
    /// без реестра — пусто (семья живёт только в облачном боте).
    fn family_targets(&self) -> Vec<FamilyTarget> {
        Vec::new()
    }
    /// row_id занятий ученика (родительские строки серий включены) —
    /// фильтр семейных напоминаний.
    fn student_lesson_rows(&self, _student_id: &str) -> Vec<String> {
        Vec::new()
    }
    /// Привязанный чат родителя ученика для напоминаний об оплате —
    /// Some((chat_id, lang)), когда чат есть и выключатель
    /// `payremindToParent` включён. Напоминание тогда летит родителю,
    /// владельцу — копия; None сохраняет старое поведение «текст владельцу».
    fn pay_parent_chat(&self, _student_id: &str) -> Option<(i64, String)> {
        None
    }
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

fn quiet_now(store: &impl JobsStore, tz: chrono_tz::Tz, now: chrono::DateTime<Utc>) -> bool {
    let h = now.with_timezone(&tz).time().hour();
    let from: u32 = store.setting("tg_quiet_from").and_then(|v| v.parse().ok()).unwrap_or(23);
    let to: u32 = store.setting("tg_quiet_to").and_then(|v| v.parse().ok()).unwrap_or(7);
    quiet_hours_active(h, from, to)
}

/// Which reminders are due at the instant `now`: `(occurrence, offset
/// minutes)` pairs. Pure decision, no clock and no storage: `now` is an
/// instant, so the arithmetic is zone-independent — the zone correctness
/// lives upstream, in the expansion that produced the occurrences.
/// A reminder is due when its moment passed and the lesson is still more
/// than 5 minutes away (catch-up after the host was off).
pub fn due_reminders<'a>(occs: &'a [Occ], offsets: &[i64], now: chrono::DateTime<Utc>) -> Vec<(&'a Occ, i64)> {
    let mut out = Vec::new();
    for o in occs {
        if o.status != "scheduled" { continue; }
        // Протухшие catch-up: занятие создано позже момента напоминания —
        // тогда remind_at давно в прошлом, а текст «через сутки» врёт.
        // Правило: напоминание, опоздавшее больше чем на половину своего
        // оффсета, протухло и молчит. Вовремя (опоздание ≈ тик) — всегда
        // честно, поэтому штатная работа не меняется.
        for m in offsets {
            let remind_at = o.start_utc - Duration::minutes(*m);
            if now < remind_at { continue; }
            if o.start_utc - now < Duration::minutes(5) { continue; }
            if now - remind_at > Duration::minutes(*m / 2) { continue; }
            out.push((o, *m));
        }
    }
    out
}

/// One jobs tick: due reminders, then the morning digest if its window is
/// open. `tz` is the tutor's wall-clock zone — on the desktop it comes from
/// the `timezone` setting, on the sync host from the tutor profile.
///
/// The store is taken by value on purpose: the async future then *owns* it,
/// so `Send` suffices for the host's implementation (rusqlite connections
/// are `Send` but not `Sync`, which rules out holding `&store` across
/// `.await` points). `now` is injected for the same reason the zone is a
/// parameter: on the sync host neither the machine clock reading nor its
/// zone may leak into per-tutor decisions.
pub async fn tick<S: JobsStore>(bot: &Bot, store: S, tz: chrono_tz::Tz, now: chrono::DateTime<Utc>) -> Result<(), String> {
    let Some(chat) = store.owner_chat() else { return Ok(()) };
    let t = texts::T(texts::lang(&store.setting("language").unwrap_or_else(|| "ru".into())));
    let fields = messages::parse_fields(store.setting("tg_fields"));
    let offs = messages::parse_offsets(store.setting("tg_offsets"));

    // ---------- reminders ----------
    let from = now.with_timezone(&tz).date_naive();
    let to = from + Duration::days(2);
    let occs = store.occurrences(tz, from, to)?;
    for (o, m) in due_reminders(&occs, &offs, now) {
        let key = format!("rem:{}:{}:{}", o.id, o.start, m);
        if !store.sent_mark(&key)? { continue; }
        let markup = if store.write_actions() {
            Some(messages::actions_markup(&t, o, store.create_ref(&o.id), store.single_student(o), now, ""))
        } else {
            None
        };
        let text = messages::reminder_text(&t, o, tz, &fields, m);
        let _ = bot.send(chat, &text, markup, false).await;
    }

    // ---------- family reminders ----------
    // Те же оффсеты и тихие часы, что у владельца, но per-target:
    // чужой тихий час не глушит чужое напоминание.
    let fam_quiet = quiet_now(&store, tz, now);
    for target in store.family_targets() {
        if target.offsets.is_empty() || fam_quiet {
            continue;
        }
        let ft = texts::T(texts::lang(&target.lang));
        let rows: std::collections::HashSet<String> =
            store.student_lesson_rows(&target.student_id).into_iter().collect();
        let mine: Vec<Occ> = occs
            .iter()
            .filter(|o| rows.contains(&o.row_id))
            .cloned()
            .collect();
        for (o, m) in due_reminders(&mine, &target.offsets, now) {
            let key = format!("famrem:{}:{}:{}:{}", target.chat_id, o.id, o.start, m);
            if !store.sent_mark(&key)? {
                continue;
            }
            let text = messages::fam_reminder_text(&ft, o, tz, m);
            let _ = bot.send(target.chat_id, &text, None, false).await;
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
        if elapsed < 30 && !quiet_now(&store, tz, now) {
            let key = format!("digest:{}:{}", local.date_naive().format("%Y%m%d"), digest_cfg);
            if store.sent_mark(&key)? {
                let today = local.date_naive();
                let occs = store.occurrences(tz, today, today)?;
                let mut msg = if occs.is_empty() {
                    t.free_day().to_string()
                } else {
                    messages::day_message(&t, today, &occs, tz, &fields, t.morning_digest())
                };
                if let Some(line) = messages::digest_homework_line(&t, store.homework_due_count(today)) {
                    msg.push('\n');
                    msg.push_str(&line);
                }
                let _ = bot.send(chat, &msg, Some(messages::reply_keyboard(&t)), true).await;
            }
        }
    }

    // ---------- evening digest (tg_evening_time "HH:MM", "" = off) ----------
    // Closure of the day: what happened, what is unpaid — and the chase
    // of ended-but-unmarked lessons with action buttons attached. A day
    // without lessons stays silent: no noise for its own sake.
    let evening_cfg = store.setting("tg_evening_time").unwrap_or_else(|| "21:00".into());
    let evening_start = evening_cfg
        .split_once(':')
        .and_then(|(h, m)| h.parse::<i64>().ok().zip(m.parse::<i64>().ok()))
        .map(|(h, m)| h * 60 + m);
    if let Some(start) = evening_start {
        let elapsed = ((local.hour() as i64 * 60 + local.minute() as i64) - start).rem_euclid(1440);
        if elapsed < 30 && !quiet_now(&store, tz, now) {
            let key = format!("edigest:{}:{}", local.date_naive().format("%Y%m%d"), evening_cfg);
            if store.sent_mark(&key)? {
                let today = local.date_naive();
                let occs = store.occurrences(tz, today, today)?;
                if !occs.is_empty() {
                    let msg = messages::evening_summary(&t, &occs, &fields, now);
                    let markup = if store.write_actions() && messages::unmarked_count(&occs, now) > 0 {
                        messages::day_actions_markup(
                            &occs,
                            tz,
                            |occ_id| store.create_ref(occ_id),
                        )
                    } else {
                        None
                    };
                    let _ = bot.send(chat, &msg, markup, true).await;
                }
            }
        }
    }

    // ---------- payment reminders (payrem_time "HH:MM" for scheduled rules) ----------
    // Quiet hours hold everything in this section: after-lesson triggers
    // re-arm on the next tick inside their recency guard, scheduled rules
    // behave exactly like the morning digest.
    if !quiet_now(&store, tz, now) {
        if let Some(template) = store.pay_template() {
            let time_cfg = store.setting("payrem_time").unwrap_or_else(|| "18:00".into());
            for rule in store.pay_rules() {
                let debt = store.pay_debt(&rule.student_id);
                if debt.is_empty() {
                    continue; // alive debt only — nobody is reminded about not owing
                }
                let total = crate::payremind::render_amounts(&debt);
                let count = debt.len() as i64;
                let name = store.student_name(&rule.student_id).unwrap_or_default();
                // Адресат: привязанный родитель с включённым выключателем
                // получает текст, владелец — копию; без родителя — как раньше,
                // готовый текст падает владельцу для ручной пересылки.
                let parent = store.pay_parent_chat(&rule.student_id);

                match rule.mode.as_str() {
                    "after_lesson" => {
                        let due: Vec<&PayDebtEntry> = debt
                            .iter()
                            .filter(|e| crate::payremind::after_lesson_due(e.end_utc, rule.after_hours, now))
                            .collect();
                        if !due.is_empty() {
                            // One message covers every due lesson of this student —
                            // the text speaks of the total debt either way, so all
                            // their keys are marked by the single send.
                            let mut marked = false;
                            for e in &due {
                                let key = format!("payrem:al:{}:{}", e.lesson_row, rule.student_id);
                                if store.sent_mark(&key)? {
                                    marked = true;
                                }
                            }
                            if marked {
                                let text = crate::payremind::render_template_html(&template, &name, &total, count);
                                if let Some((pchat, _)) = &parent {
                                    let _ = bot.send(*pchat, &text, None, true).await;
                                }
                                let _ = bot.send(chat, &text, None, true).await;
                            }
                        }
                    }
                    "weekly" | "monthly" => {
                        let fires = if rule.mode == "weekly" {
                            rule.weekday.map(|w| crate::payremind::weekly_fires(w, local.date_naive())).unwrap_or(false)
                        } else {
                            rule.month_day.map(|d| crate::payremind::monthly_fires(d, local.date_naive())).unwrap_or(false)
                        };
                        if fires && crate::payremind::window_open(local.hour() as i64, local.minute() as i64, &time_cfg) {
                            let key = format!("payrem:{}:{}:{}", &rule.mode[..1], rule.student_id, local.date_naive().format("%Y%m%d"));
                            if store.sent_mark(&key)? {
                                let text = crate::payremind::render_template_html(&template, &name, &total, count);
                                if let Some((pchat, _)) = &parent {
                                    let _ = bot.send(*pchat, &text, None, true).await;
                                }
                                let _ = bot.send(chat, &text, None, true).await;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tutor_core::{expand, LessonRow, Zone};

    fn series_row(start: &str, rule: &str) -> LessonRow {
        LessonRow {
            id: "1".into(),
            name: "Иван".into(),
            start: start.into(),
            dur: 60,
            status: "scheduled".into(),
            pay: "unpaid".into(),
            color: None,
            rule: if rule.is_empty() { None } else { Some(rule.into()) },
            parent: None,
            idate: None,
            subject: "Математика".into(),
            link: None,
            notes: None,
            cost: 30.0,
            currency: "BYN".into(),
            updated: "2024-10-01T00:00:00Z".into(),
            created: "2024-10-01T00:00:00Z".into(),
        }
    }

    /// T0.2 acceptance: a lesson "today at 19:00" with a 30-minute reminder
    /// fires at 18:30 *in the tutor's zone* — the zone of the machine the
    /// code runs on never enters the decision (it has no zone input at all).
    #[test]
    fn reminder_fires_at_tutor_wall_clock_not_the_machines() {
        let tutor_tz: chrono_tz::Tz = "Europe/Minsk".parse().unwrap(); // UTC+3 all year
        // Monday 2024-10-28 19:00 Minsk = 16:00 UTC — weekly series anchored there.
        let rows = vec![series_row("2024-10-28T16:00:00Z", "FREQ=WEEKLY;BYDAY=MO")];
        let monday = chrono::NaiveDate::from_ymd_opt(2024, 10, 28).unwrap();
        let occs = expand(&rows, tutor_tz, monday, monday);
        assert_eq!(occs.len(), 1);
        let lesson_start = occs[0].start_utc;
        assert_eq!(lesson_start, Utc.with_ymd_and_hms(2024, 10, 28, 16, 0, 0).unwrap());

        let due = |h: u32, m: u32| {
            let now = Utc.with_ymd_and_hms(2024, 10, 28, h, m, 0).unwrap();
            !due_reminders(&occs, &[30], now).is_empty()
        };
        // 18:25 Minsk = 15:25 UTC — too early; 18:35 Minsk = 15:35 UTC — fire;
        // 18:56 Minsk = 15:56 UTC — too late to catch up (lesson <5 min away).
        assert!(!due(15, 25));
        assert!(due(15, 35));
        assert!(!due(15, 56));

        // The fire instant reads 18:30 through the tutor's zone — and 15:30
        // through a host in UTC. The decision keys on the instant, so it is
        // correct in the tutor's zone wherever the host machine lives.
        let fire = lesson_start - Duration::minutes(30);
        let tutor_zone = Zone::Named(tutor_tz);
        let host_zone = Zone::Named(chrono_tz::UTC);
        assert_eq!(tutor_zone.at(fire).format("%H:%M").to_string(), "18:30");
        assert_eq!(host_zone.at(fire).format("%H:%M").to_string(), "15:30");
    }

    /// Zone choice changes which local day near-midnight instances land on —
    /// the reason expansion must use the tutor's named zone, never the host's.
    #[test]
    fn expansion_zone_decides_the_local_day() {
        // 2024-10-28 21:30 UTC = Tuesday 00:30 in Minsk, still Monday in UTC.
        let rows = vec![series_row("2024-10-28T21:30:00Z", "FREQ=WEEKLY;BYDAY=TU")];
        let monday = chrono::NaiveDate::from_ymd_opt(2024, 10, 28).unwrap();
        let sunday = chrono::NaiveDate::from_ymd_opt(2024, 11, 3).unwrap();
        let minsk: chrono_tz::Tz = "Europe/Minsk".parse().unwrap();
        let in_minsk = expand(&rows, minsk, monday, sunday);
        let in_utc = expand(&rows, chrono_tz::UTC, monday, sunday);
        // Both expansions emit one instance — but at instants 24 hours apart:
        // the anchor instant is Tuesday 00:30 in Minsk (so the series means
        // Tuesdays 00:30 there) yet still Monday 21:30 in UTC (Tuesdays 21:30
        // there). The tutor's zone is the correct reading — the host's zone
        // would shift the entire series by a day.
        assert_eq!(in_minsk.len(), 1);
        assert_eq!(in_utc.len(), 1);
        assert_eq!(in_minsk[0].start_utc, Utc.with_ymd_and_hms(2024, 10, 28, 21, 30, 0).unwrap());
        assert_eq!(in_utc[0].start_utc, Utc.with_ymd_and_hms(2024, 10, 29, 21, 30, 0).unwrap());
        assert_eq!(in_minsk[0].start_utc.with_timezone(&minsk).date_naive().to_string(), "2024-10-29");
    }

    /// Протухший catch-up: занятие создано за 16 минут до начала — моменты
    /// «за 24 ч / 2 ч / 1 ч» давно в прошлом. Стрелять «Занятие через сутки»
    /// враньё: напоминание, опоздавшее больше чем на половину оффсета, молчит.
    /// Свежий «за 15 мин» доживёт до своего момента и выстрелит вовремя.
    #[test]
    fn stale_catchup_is_suppressed() {
        let rows = vec![series_row("2024-10-28T16:00:00Z", "")];
        let day = chrono::NaiveDate::from_ymd_opt(2024, 10, 28).unwrap();
        let occs = expand(&rows, chrono_tz::UTC, day, day);
        assert_eq!(occs.len(), 1);
        let offs = [1440, 120, 60, 15];
        // За 16 минут до начала (15:44 UTC): большие оффсеты протухли,
        // 15-минутный ещё впереди — дуэпов нет вообще.
        let now = Utc.with_ymd_and_hms(2024, 10, 28, 15, 44, 0).unwrap();
        assert!(due_reminders(&occs, &offs, now).is_empty());
        // За 10 минут: 15-минутный опоздал на 5 минут — свежий, стреляет один.
        let now = Utc.with_ymd_and_hms(2024, 10, 28, 15, 50, 0).unwrap();
        let due = due_reminders(&occs, &offs, now);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, 15);
    }

    /// Штатная работа не тронута: напоминание в свой момент (и с опозданием
    /// до половины оффсета) стреляет всегда, даже когда меньшие впереди.
    #[test]
    fn on_time_reminder_never_suppressed() {
        let rows = vec![series_row("2024-10-28T16:00:00Z", "")];
        let day = chrono::NaiveDate::from_ymd_opt(2024, 10, 28).unwrap();
        let occs = expand(&rows, chrono_tz::UTC, day, day);
        let offs = [1440, 120, 60, 15];
        // Ровно за сутки — меньшие оффсеты все впереди, но 24ч стреляет.
        let now = Utc.with_ymd_and_hms(2024, 10, 27, 16, 0, 30).unwrap();
        let due = due_reminders(&occs, &offs, now);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, 1440);
        // Опоздание на полчаса для суточного — ещё свежее (720 мин запаса).
        let now = Utc.with_ymd_and_hms(2024, 10, 27, 16, 30, 0).unwrap();
        assert_eq!(due_reminders(&occs, &offs, now).len(), 1);
        // Ровно за час — часовой стреляет, большие уже помечены своими ключами.
        let now = Utc.with_ymd_and_hms(2024, 10, 28, 15, 0, 30).unwrap();
        let due = due_reminders(&occs, &offs, now);
        assert!(due.iter().any(|(_, m)| *m == 60));
    }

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
