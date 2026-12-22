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
}

async fn tick_once(bot: &Bot) -> Result<(), String> {
    let conn = open_db()?;
    let tz = occurrences::timezone(&conn);
    let store = SqliteJobs { conn };
    tutor_bot::jobs::tick(bot, store, tz, chrono::Utc::now()).await
}
