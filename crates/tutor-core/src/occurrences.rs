//! Shared lesson-occurrence expander: turns rows of `lessons` (singles,
//! recurring parents and exception rows) into concrete dated occurrences.
//!
//! This is the pure engine: input rows arrive already loaded (and with
//! display names resolved) — the crate never touches a database. The desktop
//! app and the sync host share the expansion so every surface (calendar,
//! finance, Telegram, phone page) renders the same schedule.

use chrono::{DateTime, Datelike, Duration, NaiveDate, SecondsFormat, TimeZone, Utc, Weekday};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Occ {
    /// Row id for singles/exceptions, `<series id>@YYYYMMDD` for generated instances.
    pub id: String,
    pub name: String,
    pub start: String,
    pub duration_minutes: i64,
    pub status: String,
    pub payment_status: String,
    pub color: Option<String>,
    #[serde(skip)]
    pub subject: String,
    #[serde(skip)]
    pub link: Option<String>,
    #[serde(skip)]
    pub notes: Option<String>,
    #[serde(skip)]
    pub cost: f64,
    #[serde(skip)]
    pub currency: String,
    #[serde(skip)]
    pub start_utc: DateTime<Utc>,
    /// Underlying `lessons.id` — the parent row for generated instances.
    #[serde(skip)]
    pub row_id: String,
    /// `toISOString()`-style instant for generated series instances
    /// (used to build frontend `parent::ISO` ids); `None` for real rows.
    #[serde(skip)]
    pub instance_iso: Option<String>,
}

impl Occ {
    /// Slot key shared with the frontend: row id for real rows,
    /// `<row>::<instance iso>` for generated series instances — exactly the
    /// frontend expanded-lesson id. Informational back-reference for homework.
    pub fn slot_key(&self) -> String {
        match &self.instance_iso {
            Some(iso) => format!("{}::{}", self.row_id, iso),
            None => self.row_id.clone(),
        }
    }
}

/// One `lessons` row as the expander needs it. Field names mirror the Rust
/// side of the table; display names must be resolved by the caller before
/// expansion (the same-student dedupe groups by `name`).
#[derive(Clone, Debug)]
pub struct LessonRow {
    pub id: String,
    pub name: String,
    pub start: String,
    pub dur: i64,
    pub status: String,
    pub pay: String,
    pub color: Option<String>,
    pub rule: Option<String>,
    pub parent: Option<String>,
    pub idate: Option<String>,
    pub subject: String,
    pub link: Option<String>,
    pub notes: Option<String>,
    pub cost: f64,
    pub currency: String,
    pub updated: String,
    pub created: String,
}

/// Which exception wins a slot: finalized status first, then the most
/// recently updated/created row, then id — deterministic everywhere.
pub fn exception_rank<'a>(status: &str, updated_at: &'a str, created_at: &'a str, id: &'a str) -> (u8, &'a str, &'a str, &'a str) {
    let s = match status {
        "completed" => 4,
        "no_show" => 3,
        "cancelled" => 2,
        _ => 1,
    };
    (s, updated_at, created_at, id)
}

/// All occurrences whose local date falls in `[from, to]`, sorted by start.
/// Deduped by occurrence id, then by (student, instant): when two rows
/// produce the same card — e.g. a cancelled exception plus a standalone
/// lesson that replaced it — the more informative one wins (non-cancelled
/// first, then real rows over series exceptions).
pub fn expand(rows: &[LessonRow], tz: chrono_tz::Tz, from: NaiveDate, to: NaiveDate) -> Vec<Occ> {
    let mut out: Vec<Occ> = Vec::new();
    let mut used_exceptions: HashSet<String> = HashSet::new();
    // Ids of occurrences emitted from exception rows — the (student, instant)
    // dedupe below prefers a real record over a cancelled exception.
    let mut exception_ids: HashSet<String> = HashSet::new();

    // Exceptions grouped by parent id, resolved to their slot's instant.
    let mut exceptions: HashMap<String, Vec<&LessonRow>> = HashMap::new();
    for r in rows {
        if let (Some(pid), Some(_)) = (&r.parent, &r.idate) {
            exceptions.entry(pid.clone()).or_default().push(r);
        }
    }

    for r in rows {
        if r.parent.is_some() {
            continue; // handled after the series pass
        }

        let parsed_rule = r.rule.as_deref().and_then(parse_rule);
        if let Some((mut bydays, interval, until, count)) = parsed_rule {
            if let Ok(start_utc) = r.start.parse::<DateTime<Utc>>() {
                let anchor = start_utc.with_timezone(&tz);
                let anchor_date = anchor.date_naive();
                let time = anchor.time();
                if bydays.is_empty() {
                    bydays = vec![anchor_date.weekday()];
                }
                let monday = anchor_date - Duration::days(anchor_date.weekday().num_days_from_monday() as i64);
                let exs = exceptions.get(&r.id).cloned().unwrap_or_default();

                let mut emitted_total = 0i64;
                let mut week = monday;
                'weeks: while week <= to {
                    for wd in &bydays {
                        let d = week + Duration::days(wd.num_days_from_monday() as i64);
                        if d < anchor_date {
                            continue;
                        }
                        let Some(local_dt) = tz.from_local_datetime(&d.and_time(time)).single() else {
                            continue;
                        };
                        let occ_utc = local_dt.with_timezone(&Utc);
                        emitted_total += 1;
                        if count.map(|c| emitted_total > c).unwrap_or(false) {
                            break 'weeks;
                        }
                        // UNTIL is an exclusive instant (matches the frontend).
                        if until.map(|u| occ_utc >= u).unwrap_or(false) {
                            break 'weeks;
                        }
                        if d < from || d > to {
                            continue;
                        }
                        // Slot overridden by exception row(s)? Pick the best one.
                        let slot_matches: Vec<&LessonRow> = exs
                            .iter()
                            .copied()
                            .filter(|e| {
                                parse_any_date(e.idate.as_deref().unwrap_or(""), tz) == Some(d)
                            })
                            .collect();
                        for m in &slot_matches {
                            used_exceptions.insert(m.id.clone());
                        }
                        if let Some(best) = pick_exception(&slot_matches) {
                            // Emit even cancelled exceptions: they stay visible
                            // in the schedule (finance/overlaps filter them).
                            if let Ok(dt) = best.start.parse::<DateTime<Utc>>() {
                                let bd = dt.with_timezone(&tz).date_naive();
                                if bd >= from && bd <= to {
                                    exception_ids.insert(best.id.clone());
                                    out.push(mk_occ(best, best.id.clone(), dt, None));
                                }
                            }
                        } else {
                            out.push(mk_occ(
                                r,
                                format!("{}@{}", r.id, d.format("%Y%m%d")),
                                occ_utc,
                                Some(occ_utc.to_rfc3339_opts(SecondsFormat::Millis, true)),
                            ));
                        }
                    }
                    week += Duration::weeks(interval.max(1));
                }
            }
        } else if let Ok(dt) = r.start.parse::<DateTime<Utc>>() {
            let d = dt.with_timezone(&tz).date_naive();
            if d >= from && d <= to {
                out.push(mk_occ(r, r.id.clone(), dt, None));
            }
        }
    }

    // Exception rows not consumed by a series slot (e.g. rescheduled away).
    for r in rows {
        if r.parent.is_none() || used_exceptions.contains(&r.id) {
            continue;
        }
        if let Ok(dt) = r.start.parse::<DateTime<Utc>>() {
            let d = dt.with_timezone(&tz).date_naive();
            if d >= from && d <= to {
                exception_ids.insert(r.id.clone());
                out.push(mk_occ(r, r.id.clone(), dt, None));
            }
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    out.retain(|o| seen.insert(o.id.clone()));

    // Same student + same instant from several rows (a cancelled exception
    // plus the standalone lesson that replaced it) renders as duplicate
    // cards. Cancelled occurrences never win such a collision: drop them
    // when a live row covers the slot, or keep the real row when all
    // colliding rows are cancelled.
    let mut groups: HashMap<(String, i64), Vec<usize>> = HashMap::new();
    for (i, o) in out.iter().enumerate() {
        groups
            .entry((o.name.clone(), o.start_utc.timestamp()))
            .or_default()
            .push(i);
    }
    let mut keep = vec![true; out.len()];
    for idxs in groups.values() {
        if idxs.len() < 2 {
            continue;
        }
        if idxs.iter().any(|&i| out[i].status != "cancelled") {
            for &i in idxs {
                if out[i].status == "cancelled" {
                    keep[i] = false;
                }
            }
        } else {
            let best = idxs
                .iter()
                .copied()
                .max_by_key(|&i| u8::from(!exception_ids.contains(&out[i].id)))
                .unwrap();
            for &i in idxs {
                if i != best {
                    keep[i] = false;
                }
            }
        }
    }
    let mut idx = 0usize;
    out.retain(|_| {
        let k = keep[idx];
        idx += 1;
        k
    });
    out.sort_by_key(|o| o.start_utc);
    out
}

/// UTC instants of weekly series slots in `[from, to]` — the same local-tz
/// expansion `expand` uses internally (BYDAY/INTERVAL/COUNT, exclusive UNTIL),
/// without exception handling. For per-student aggregates (finance) that
/// resolve exceptions themselves.
pub fn expand_weekly_starts_local(
    anchor_utc: DateTime<Utc>,
    rule: &Option<String>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    tz: chrono_tz::Tz,
) -> Vec<DateTime<Utc>> {
    let Some((mut bydays, interval, until, count)) = rule.as_deref().and_then(parse_rule) else {
        return Vec::new();
    };
    let anchor = anchor_utc.with_timezone(&tz);
    let anchor_date = anchor.date_naive();
    let time = anchor.time();
    if bydays.is_empty() {
        bydays = vec![anchor_date.weekday()];
    }
    let monday = anchor_date - Duration::days(anchor_date.weekday().num_days_from_monday() as i64);
    let to_d = to.with_timezone(&tz).date_naive();

    let mut out = Vec::new();
    let mut emitted = 0i64;
    let mut week = monday;
    'weeks: while week <= to_d {
        for wd in &bydays {
            let d = week + Duration::days(wd.num_days_from_monday() as i64);
            if d < anchor_date {
                continue;
            }
            let Some(local_dt) = tz.from_local_datetime(&d.and_time(time)).single() else {
                continue;
            };
            let occ_utc = local_dt.with_timezone(&Utc);
            emitted += 1;
            if count.map(|c| emitted > c).unwrap_or(false) {
                break 'weeks;
            }
            if until.map(|u| occ_utc >= u).unwrap_or(false) {
                break 'weeks;
            }
            if occ_utc >= from && occ_utc <= to {
                out.push(occ_utc);
            }
        }
        week += Duration::weeks(interval.max(1));
    }
    out
}

/// Prefer the newest exception when several exist for one slot
/// (completed > no_show > cancelled > other, then latest update).
fn pick_exception<'a>(matches: &[&'a LessonRow]) -> Option<&'a LessonRow> {
    matches
        .iter()
        .max_by_key(|m| exception_rank(&m.status, &m.updated, &m.created, &m.id))
        .copied()
}

fn mk_occ(r: &LessonRow, id: String, utc: DateTime<Utc>, instance_iso: Option<String>) -> Occ {
    Occ {
        id,
        name: r.name.clone(),
        start: utc.to_rfc3339(),
        duration_minutes: r.dur,
        status: r.status.clone(),
        payment_status: r.pay.clone(),
        color: r.color.clone(),
        subject: r.subject.clone(),
        link: r.link.clone(),
        notes: r.notes.clone(),
        cost: r.cost,
        currency: r.currency.clone(),
        start_utc: utc,
        row_id: r.id.clone(),
        instance_iso,
    }
}

pub fn parse_any_date(s: &str, tz: chrono_tz::Tz) -> Option<NaiveDate> {
    if let Ok(dt) = s.parse::<DateTime<Utc>>() {
        return Some(dt.with_timezone(&tz).date_naive());
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

pub type ParsedRule = (Vec<Weekday>, i64, Option<DateTime<Utc>>, Option<i64>);

pub fn parse_rule(rule: &str) -> Option<ParsedRule> {
    let mut freq = String::new();
    let mut bydays: Vec<Weekday> = Vec::new();
    let mut interval: i64 = 1;
    let mut until: Option<DateTime<Utc>> = None;
    let mut count: Option<i64> = None;
    for part in rule.split(';') {
        let mut kv = part.splitn(2, '=');
        let (k, v) = (kv.next()?, kv.next()?);
        match k {
            "FREQ" => freq = v.to_string(),
            "BYDAY" => {
                for d in v.split(',') {
                    let wd = match d {
                        "MO" => Weekday::Mon,
                        "TU" => Weekday::Tue,
                        "WE" => Weekday::Wed,
                        "TH" => Weekday::Thu,
                        "FR" => Weekday::Fri,
                        "SA" => Weekday::Sat,
                        "SU" => Weekday::Sun,
                        _ => continue,
                    };
                    bydays.push(wd);
                }
            }
            "INTERVAL" => interval = v.parse().unwrap_or(1),
            "COUNT" => count = v.parse().ok(),
            "UNTIL" => {
                until = v.parse::<DateTime<Utc>>().ok().or_else(|| {
                    v.get(..10)
                        .and_then(|p| NaiveDate::parse_from_str(p, "%Y-%m-%d").ok())
                        .or_else(|| NaiveDate::parse_from_str(v, "%Y%m%d").ok())
                        .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc())
                });
            }
            _ => {}
        }
    }
    if freq != "WEEKLY" {
        return None;
    }
    bydays.sort_by_key(|w| w.num_days_from_monday());
    Some((bydays, interval, until, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_local_byday_uses_local_weekday() {
        // Anchor: 2026-07-07 00:30 Europe/Moscow = 2026-07-06T21:30Z (UTC date is Monday,
        // local date is Tuesday). BYDAY=TU was written for the LOCAL weekday.
        let tz = chrono_tz::Europe::Moscow;
        let anchor = "2026-07-06T21:30:00Z".parse::<DateTime<Utc>>().unwrap();
        let rule = Some("FREQ=WEEKLY;BYDAY=TU".to_string());
        let from = "2026-07-06T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let to = "2026-07-22T00:00:00Z".parse::<DateTime<Utc>>().unwrap();

        let starts = expand_weekly_starts_local(anchor, &rule, from, to, tz);
        let got: Vec<String> = starts.iter().map(|d| d.to_rfc3339()).collect();
        // Tuesdays 00:30 local: Jul 7, 14, 21 -> UTC 21:30 the day before.
        assert_eq!(
            got,
            vec![
                "2026-07-06T21:30:00+00:00".to_string(),
                "2026-07-13T21:30:00+00:00".to_string(),
                "2026-07-20T21:30:00+00:00".to_string(),
            ]
        );
        for s in &starts {
            assert_eq!(s.with_timezone(&tz).weekday(), Weekday::Tue);
        }
    }

    #[test]
    fn expand_local_keeps_wall_clock_across_dst() {
        // Berlin switches CET->CEST on 2026-03-29. Weekly series at 23:30 local
        // must stay at 23:30 local (shift in UTC), not drift to 00:30 next day.
        let tz = chrono_tz::Europe::Berlin;
        let anchor = "2026-03-28T22:30:00Z".parse::<DateTime<Utc>>().unwrap(); // Sat 23:30 CET
        let rule = Some("FREQ=WEEKLY".to_string());
        let from = "2026-03-28T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let to = "2026-04-12T00:00:00Z".parse::<DateTime<Utc>>().unwrap();

        let starts = expand_weekly_starts_local(anchor, &rule, from, to, tz);
        let local: Vec<String> = starts
            .iter()
            .map(|d| d.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string())
            .collect();
        assert_eq!(
            local,
            vec![
                "2026-03-28 23:30".to_string(),
                "2026-04-04 23:30".to_string(),
                "2026-04-11 23:30".to_string(),
            ]
        );
    }
}
