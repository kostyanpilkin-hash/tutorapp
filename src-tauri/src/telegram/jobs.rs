//! Desktop runner of the shared scheduled jobs: the 30-second loop and the
//! SQLite-backed `JobsStore`. The "what and when" itself lives in
//! `tutor_bot::jobs` — same code the sync host will run.

use super::api::Bot;
use super::{create_ref, is_running, open_db, owner_chat, sent_mark, setting};
use crate::occurrences;
use chrono::NaiveDate;
use rusqlite::Connection;
use tutor_bot::jobs::JobsStore;
use tutor_core::Occ;

pub async fn jobs_loop(bot: Bot, run_id: u64) {
    // Small initial delay so the app finishes startup.
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    loop {
        if !is_running(run_id) { return; }
        if let Err(e) = tick_once(&bot).await {
            eprintln!("tg jobs error: {e}");
        }
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    }
}

/// Read settings/occurrences and mark sends through one SQLite connection
/// owned by the tick — `tick` consumes the store, so the connection never
/// crosses `.await` as a shared reference (it is `Send`, not `Sync`).
struct SqliteJobs {
    conn: Connection,
}

impl JobsStore for SqliteJobs {
    fn setting(&self, key: &str) -> Option<String> {
        setting(&self.conn, key)
    }

    fn owner_chat(&self) -> Option<i64> {
        owner_chat(&self.conn)
    }

    fn sent_mark(&self, key: &str) -> Result<bool, String> {
        sent_mark(&self.conn, key)
    }

    fn occurrences(&self, tz: chrono_tz::Tz, from: NaiveDate, to: NaiveDate) -> Result<Vec<Occ>, String> {
        occurrences::collect(&self.conn, tz, from, to)
    }

    fn create_ref(&self, occ_id: &str) -> i64 {
        create_ref(&self.conn, occ_id)
    }

    fn single_student(&self, occ: &Occ) -> bool {
        super::handlers::single_student_of_occ(&self.conn, &occ.id).is_some()
    }

    fn homework_due_count(&self, date: NaiveDate) -> i64 {
        crate::commands::homework::homework_active_count_for_day(&self.conn, date)
    }

    fn pay_rules(&self) -> Vec<tutor_bot::jobs::PayRule> {
        let mut stmt = match self.conn.prepare(
            "SELECT id, payment_reminder_mode, reminder_after_hours, reminder_weekday, reminder_month_day
             FROM students WHERE payment_reminder_mode IN ('after_lesson','weekly','monthly') AND archived = 0",
        ) {
            Ok(st) => st,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok(tutor_bot::jobs::PayRule {
                student_id: r.get(0)?,
                mode: r.get(1)?,
                after_hours: r.get(2)?,
                weekday: r.get(3)?,
                month_day: r.get(4)?,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    fn pay_debt(&self, student_id: &str) -> Vec<tutor_bot::jobs::PayDebtEntry> {
        let entries = crate::commands::payremind::student_open_debt(&self.conn, student_id).unwrap_or_default();
        entries
            .into_iter()
            .filter(|e| !e.debt_archived)
            .filter_map(|e| {
                let start = e.start_at.parse::<chrono::DateTime<chrono::Utc>>().ok()?;
                Some(tutor_bot::jobs::PayDebtEntry {
                    lesson_row: e.lesson_id.clone(),
                    end_utc: start + chrono::Duration::minutes(e.duration_minutes),
                    cost: e.cost,
                    currency: e.currency.clone(),
                })
            })
            .collect()
    }

    fn pay_template(&self) -> Option<String> {
        crate::commands::templates::default_template(&self.conn).ok().map(|t| t.text)
    }

    fn student_name(&self, student_id: &str) -> Option<String> {
        self.conn
            .query_row("SELECT name FROM students WHERE id = ?1", rusqlite::params![student_id], |r| r.get(0))
            .ok()
    }
}

async fn tick_once(bot: &Bot) -> Result<(), String> {
    tick_once_at(bot, chrono::Utc::now()).await
}

/// Test-harness entry: run one jobs tick as if "now" were the given instant.
pub(crate) async fn tick_once_at(bot: &Bot, now: chrono::DateTime<chrono::Utc>) -> Result<(), String> {
    let conn = open_db()?;
    let tz = occurrences::timezone(&conn);
    let store = SqliteJobs { conn };
    tutor_bot::jobs::tick(bot, store, tz, now).await
}
