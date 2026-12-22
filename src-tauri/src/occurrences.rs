//! Database adapter over the shared occurrence engine (`tutor-core`):
//! loads `lessons` rows, resolves display names and expands them into dated
//! occurrences. Used by the phone page, the Telegram bot, the scheduler and
//! lesson commands. The expansion itself is pure and lives in `tutor-core`
//! so the sync host produces the same schedule.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use rusqlite::Connection;

pub use tutor_core::{expand_weekly_starts_local, parse_any_date, parse_rule, Occ};
use tutor_core::LessonRow;

pub fn timezone(conn: &Connection) -> chrono_tz::Tz {
    conn.query_row("SELECT value FROM settings WHERE key = 'timezone'", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|v| v.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::Tz::Europe__Moscow)
}

/// All occurrences whose local date falls in `[from, to]`, sorted by start.
/// Thin wrapper over `tutor_core::expand`: rows are loaded here, display
/// names resolved through lesson_students → students (orphaned lessons keep
/// their stored `student_name`), expansion and dedupe are pure.
pub fn collect(conn: &Connection, tz: chrono_tz::Tz, from: NaiveDate, to: NaiveDate) -> Result<Vec<Occ>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, student_name, start_at, duration_minutes, status, payment_status, color,
                    recurrence_rule, recurrence_parent_id, recurrence_instance_date,
                    subject, link, notes, cost, currency, updated_at, created_at
             FROM lessons",
        )
        .map_err(|e| e.to_string())?;
    let mut rows: Vec<LessonRow> = stmt
        .query_map([], |r| {
            Ok(LessonRow {
                id: r.get(0)?,
                name: r.get(1)?,
                start: r.get(2)?,
                dur: r.get(3)?,
                status: r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "scheduled".into()),
                pay: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                color: r.get(6)?,
                rule: r.get(7)?,
                parent: r.get(8)?,
                idate: r.get(9)?,
                subject: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                link: r.get(11)?,
                notes: r.get(12)?,
                cost: r.get::<_, Option<f64>>(13)?.unwrap_or(0.0),
                currency: r.get::<_, Option<String>>(14)?.unwrap_or_default(),
                updated: r.get::<_, Option<String>>(15)?.unwrap_or_default(),
                created: r.get::<_, Option<String>>(16)?.unwrap_or_default(),
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let display_names = crate::commands::lessons::lesson_display_names(conn)?;
    for r in rows.iter_mut() {
        if let Some(n) = display_names.get(&r.id) {
            n.clone_into(&mut r.name);
        }
    }

    Ok(tutor_core::expand(&rows, tz, from, to))
}

/// Resolves an occurrence id back to a concrete row, creating an exception
/// row for generated series instances. Returns the row id to update.
pub fn materialize(conn: &Connection, occ_id: &str, tz: chrono_tz::Tz) -> Result<String, String> {
    let Some((parent_id, ymd)) = occ_id.split_once('@') else {
        return Ok(occ_id.to_string());
    };
    let date = NaiveDate::parse_from_str(ymd, "%Y%m%d").map_err(|e| e.to_string())?;
    let parent_start: String = conn
        .query_row("SELECT start_at FROM lessons WHERE id = ?1", [parent_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let anchor = parent_start.parse::<DateTime<Utc>>().map_err(|e| e.to_string())?.with_timezone(&tz);
    let instance_utc = tz
        .from_local_datetime(&date.and_time(anchor.time()))
        .single()
        .ok_or("ambiguous local time")?
        .with_timezone(&Utc);
    let instance_key = instance_utc.to_rfc3339();

    // Existing exception for this slot?
    let mut stmt = conn
        .prepare("SELECT id, recurrence_instance_date FROM lessons WHERE recurrence_parent_id = ?1")
        .map_err(|e| e.to_string())?;
    let existing = stmt
        .query_map([parent_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .find(|(_, d)| parse_any_date(d, tz) == Some(date))
        .map(|(id, _)| id);
    if let Some(id) = existing {
        return Ok(id);
    }

    let new_id = uuid::Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, cost, currency, link, notes, materials, materials_link,
                              status, payment_status, recurrence_rule, recurrence_parent_id, recurrence_instance_date, color, created_at, updated_at)
         SELECT ?1, student_name, subject, ?2, duration_minutes, cost, currency, link, notes, materials, materials_link,
                'scheduled', payment_status, NULL, ?3, ?4, color, ?5, ?5
         FROM lessons WHERE id = ?3",
        rusqlite::params![new_id, instance_key, parent_id, instance_key, now],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO lesson_students (lesson_id, student_id, cost, currency, payment_status)
         SELECT ?1, student_id, cost, currency, payment_status FROM lesson_students WHERE lesson_id = ?2",
        rusqlite::params![new_id, parent_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(new_id)
}

#[cfg(test)]
mod realdb_tests {
    use super::*;
    use chrono::{DateTime, Datelike, Duration, NaiveTime, Timelike, Utc, Weekday};
    use rusqlite::Connection;

    // ── Legacy UTC-anchored expander (deleted in the finance-expanders wave).
    // Kept here ONLY as the before/after oracle for real-DB diffs.
    fn legacy_weekday(code: &str) -> Option<Weekday> {
        match code.to_uppercase().as_str() {
            "MO" => Some(Weekday::Mon),
            "TU" => Some(Weekday::Tue),
            "WE" => Some(Weekday::Wed),
            "TH" => Some(Weekday::Thu),
            "FR" => Some(Weekday::Fri),
            "SA" => Some(Weekday::Sat),
            "SU" => Some(Weekday::Sun),
            _ => None,
        }
    }

    fn legacy_expand_utc(
        anchor: DateTime<Utc>,
        rule: &Option<String>,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Vec<DateTime<Utc>> {
        let mut until = None;
        let mut count = None;
        let mut bydays: Vec<Weekday> = Vec::new();
        if let Some(r) = rule {
            for part in r.split(';') {
                let p = part.trim();
                if let Some(raw) = p.strip_prefix("UNTIL=").or_else(|| p.strip_prefix("until=")) {
                    if let Ok(dt) = raw.parse::<DateTime<Utc>>() {
                        until = Some(dt);
                    }
                } else if let Some(raw) =
                    p.strip_prefix("COUNT=").or_else(|| p.strip_prefix("count="))
                {
                    if let Ok(n) = raw.parse::<u32>() {
                        if n > 0 {
                            count = Some(n);
                        }
                    }
                } else if let Some(raw) =
                    p.strip_prefix("BYDAY=").or_else(|| p.strip_prefix("byday="))
                {
                    bydays = raw.split(',').filter_map(|c| legacy_weekday(c.trim())).collect();
                }
            }
        }
        let anchor_weekday = anchor.weekday();
        let time = NaiveTime::from_hms_opt(anchor.hour(), anchor.minute(), anchor.second())
            .unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
        let mut result = Vec::new();
        let mut cursor = anchor.date_naive();
        let mut emitted: u32 = 0;
        let hard_limit = anchor + Duration::days(366 * 5);
        while cursor <= to.date_naive() {
            let wd = cursor.weekday();
            let matches = if bydays.is_empty() { wd == anchor_weekday } else { bydays.contains(&wd) };
            if matches {
                let occurrence = cursor.and_time(time).and_utc();
                if occurrence + Duration::seconds(1) < anchor {
                    cursor = cursor.succ_opt().unwrap_or(cursor);
                    continue;
                }
                emitted += 1;
                if let Some(c) = count {
                    if emitted > c {
                        break;
                    }
                }
                if let Some(u) = until {
                    if occurrence >= u {
                        break;
                    }
                }
                if occurrence > hard_limit {
                    break;
                }
                if occurrence >= from && occurrence <= to {
                    result.push(occurrence);
                }
            }
            match cursor.succ_opt() {
                Some(n) => cursor = n,
                None => break,
            }
        }
        result
    }

    /// Before/after diff of finance expansion on a real DB copy.
    /// `PARITY_DB=<copy> cargo test -- --ignored finance_expansion_diff`
    #[test]
    #[ignore]
    fn finance_expansion_diff() {
        let db = std::env::var("PARITY_DB").expect("PARITY_DB");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let tz = timezone(&conn);

        let mut stmt = conn
            .prepare(
                "SELECT id, start_at, recurrence_rule FROM lessons
                 WHERE recurrence_rule LIKE '%WEEKLY%'
                   AND (recurrence_parent_id IS NULL OR recurrence_parent_id = '')",
            )
            .unwrap();
        let parents: Vec<(String, String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();

        let now = Utc::now();
        let from = now - Duration::days(400);
        let to = now + Duration::days(400);

        let mut identical = 0;
        let mut diffs = 0;
        for (id, start_at, rule) in &parents {
            let anchor: DateTime<Utc> = match start_at.parse() {
                Ok(a) => a,
                Err(_) => continue,
            };
            let old = legacy_expand_utc(anchor, rule, from, to);
            let new = expand_weekly_starts_local(anchor, rule, from, to, tz);
            if old == new {
                identical += 1;
                continue;
            }
            diffs += 1;
            let old_set: std::collections::HashSet<String> =
                old.iter().map(|d| d.to_rfc3339()).collect();
            let new_set: std::collections::HashSet<String> =
                new.iter().map(|d| d.to_rfc3339()).collect();
            let only_old: Vec<&String> = old_set.iter().filter(|s| !new_set.contains(*s)).collect();
            let only_new: Vec<&String> = new_set.iter().filter(|s| !old_set.contains(*s)).collect();
            println!(
                "DIFF parent {id} rule={rule:?}\n  only-utc-algo: {only_old:?}\n  only-local-algo: {only_new:?}"
            );
        }
        println!(
            "tz={tz}, parents={}, identical={}, diffs={diffs}",
            parents.len(),
            identical
        );
    }
}
