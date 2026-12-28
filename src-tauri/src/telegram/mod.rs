pub(crate) mod handlers;
pub(crate) mod jobs;
#[cfg(test)]
mod golden;

// The Bot API client and all texts live in the shared `tutor-bot` crate;
// re-exported so `super::api::` / `super::texts::` paths inside this module
// keep working unchanged.
pub use tutor_bot::{api, texts};

use crate::db::{self, AppState};
use crate::occurrences;
use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use std::sync::atomic::{AtomicU64, Ordering};

/// Bumping this id stops all running bot loops (polling + jobs).
static RUN: AtomicU64 = AtomicU64::new(0);

pub fn open_db() -> Result<Connection, String> {
    let conn = Connection::open(db::db_path()).map_err(|e| e.to_string())?;
    // foreign_keys обязателен: каскадные удаления журналируются построчно,
    // и соединение без каскадов расходится с остальными писателями (находка аудита Д4).
    conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")
        .map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).ok()
}

fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![key, value])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(crate) fn bot_and_chat(conn: &Connection) -> Option<(api::Bot, i64)> {
    let token = setting(conn, "tg_token")?;
    let chat: i64 = conn
        .query_row("SELECT chat_id FROM telegram_chats WHERE role = 'owner' LIMIT 1", [], |r| r.get(0))
        .ok()?;
    Some((api::Bot::new(&token), chat))
}

pub fn lang(conn: &Connection) -> texts::T {
    texts::T(texts::lang(&setting(conn, "language").unwrap_or_else(|| "ru".into())))
}

// ---------- Tauri commands ----------

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/types/bindings/")]
pub struct TgStatus {
    token_set: bool,
    linked: bool,
    #[ts(type = "number | null")]
    chat_id: Option<i64>,
    pairing_code: Option<String>,
    last_error: Option<String>,
    username: Option<String>,
}

#[tauri::command]
pub fn tg_status(state: tauri::State<AppState>) -> Result<TgStatus, String> {
    state.pool.with_conn(|conn| {
        let linked: Option<i64> = conn
            .query_row("SELECT chat_id FROM telegram_chats WHERE role = 'owner' LIMIT 1", [], |r| r.get(0))
            .ok();
        Ok(TgStatus {
            token_set: setting(conn, "tg_token").is_some(),
            linked: linked.is_some(),
            chat_id: linked,
            pairing_code: None,
            last_error: setting(conn, "tg_last_error"),
            username: setting(conn, "tg_bot_username"),
        })
    })
}

/// Saves the bot token, validates it against Telegram, (re)starts the bot and
/// returns a pairing code for /start.
#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/types/bindings/")]
pub struct TgConnectResult {
    username: String,
    code: String,
}

#[tauri::command]
pub async fn tg_connect(state: tauri::State<'_, AppState>, token: String) -> Result<TgConnectResult, String> {
    let token = token.trim().to_string();
    if token.len() < 20 {
        return Err("invalid token".into());
    }
    let bot = api::Bot::new(&token);
    let me = bot.get_me().await.map_err(|e| format!("Telegram: {e}"))?;
    let username = me.username.unwrap_or_default();
    let code = format!("{:06}", (rand_code() % 900000) + 100000);
    state.pool.with_conn(|conn| {
        set_setting(conn, "tg_token", &token)?;
        set_setting(conn, "tg_bot_username", &username)?;
        // Fresh pairing code valid 10 minutes.
        set_setting(conn, "tg_pair_code", &code)?;
        let exp = (Utc::now() + chrono::Duration::minutes(10)).to_rfc3339();
        set_setting(conn, "tg_pair_exp", &exp)
    })?;
    start_bot().await;
    Ok(TgConnectResult { username, code })
}

fn rand_code() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    (nanos ^ (nanos >> 64)) as u64
}

#[tauri::command]
pub async fn tg_disconnect(state: tauri::State<'_, AppState>) -> Result<(), String> {
    RUN.fetch_add(1, Ordering::SeqCst);
    state.pool.with_conn(|conn| {
        conn.execute("DELETE FROM settings WHERE key IN ('tg_token', 'tg_bot_username', 'tg_pair_code', 'tg_pair_exp', 'tg_last_error')", [])
            .map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM telegram_chats", []).map_err(|e| e.to_string())?;
        Ok(())
    })
}

/// Переключение «бот в облаке»: гасит локальные циклы (RUN bump) и
/// перезапускает — в режиме cloud start_bot сразу выходит.
#[tauri::command]
pub async fn tg_bot_mode(state: tauri::State<'_, AppState>, cloud: bool) -> Result<(), String> {
    state.pool.with_conn(|conn| {
        set_setting(conn, "tg_bot_mode", if cloud { "cloud" } else { "local" })
    })?;
    start_bot().await;
    Ok(())
}

#[tauri::command]
pub async fn tg_test() -> Result<(), String> {
    let conn = open_db()?;
    let (bot, chat) = bot_and_chat(&conn).ok_or("not linked")?;
    let t = lang(&conn);
    bot.send(chat, t.test_ok(), Some(handlers::reply_keyboard(&t)), true)
        .await
        .map(|_| ())
}

/// Current bot settings exposed to the UI (read-only; edited in the bot itself).
#[tauri::command]
pub fn tg_preferences(state: tauri::State<AppState>) -> Result<serde_json::Value, String> {
    state.pool.with_conn(|conn| {
        Ok(serde_json::json!({
            "offsets": handlers::offsets(conn),
            "fields": handlers::field_flags(conn),
            "digest_time": setting(conn, "tg_digest_time").unwrap_or_else(|| "09:00".into()),
            "evening_time": setting(conn, "tg_evening_time").unwrap_or_else(|| "21:00".into()),
            "quiet_from": setting(conn, "tg_quiet_from").unwrap_or_else(|| "23".into()),
            "quiet_to": setting(conn, "tg_quiet_to").unwrap_or_else(|| "7".into()),
            "bot_mode": setting(conn, "tg_bot_mode").unwrap_or_else(|| "local".into()),
        }))
    })
}

/// Starts the bot (called on app start and after tg_connect).
pub async fn start_bot() {
    let run_id = RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let conn = match open_db() {
        Ok(c) => c,
        Err(_) => return,
    };
    // The poll loop must run even before the owner links (pairing happens
    // via /start + code), so only the token is required here.
    let Some(token) = setting(&conn, "tg_token") else { return };
    // Бот может жить в облаке (тот же токен поллит сервер) — тогда
    // локальные циклы спят, чтобы не драться за getUpdates. Рубильник —
    // настройка tg_bot_mode: "cloud" | anything else.
    if setting(&conn, "tg_bot_mode").as_deref() == Some("cloud") {
        return;
    }
    // Fresh start: drop a stale poll error left by a previous run.
    let _ = conn.execute("DELETE FROM settings WHERE key = 'tg_last_error'", []);
    let bot = api::Bot::new(&token);
    let t = lang(&conn);
    let _ = bot
        .set_commands(&[
            ("today", t.today()),
            ("tomorrow", t.tomorrow()),
            ("week", t.week()),
            ("morning", t.morning_digest()),
            ("evening", t.evening_digest()),
            ("debts", t.debts()),
            ("stats", t.stats()),
            ("settings", t.settings()),
        ])
        .await;

    let bot_poll = bot.clone();
    tauri::async_runtime::spawn(async move {
        handlers::poll_loop(bot_poll, run_id).await;
    });
    let bot_jobs = bot.clone();
    tauri::async_runtime::spawn(async move {
        jobs::jobs_loop(bot_jobs, run_id).await;
    });
}

pub fn is_running(run_id: u64) -> bool {
    RUN.load(Ordering::SeqCst) == run_id
}

// ---------- shared helpers for handlers/jobs ----------

pub fn owner_chat(conn: &Connection) -> Option<i64> {
    conn.query_row("SELECT chat_id FROM telegram_chats WHERE role = 'owner' LIMIT 1", [], |r| r.get(0)).ok()
}

/// Stores a short numeric handle for a lesson occurrence so callback_data
/// stays under Telegram's 64-byte limit.
fn create_ref(conn: &Connection, occ_id: &str) -> i64 {
    if let Ok(r) = conn.query_row(
        "SELECT id FROM telegram_refs WHERE lesson_key = ?1 LIMIT 1",
        params![occ_id],
        |r| r.get::<_, i64>(0),
    ) {
        return r;
    }
    let _ = conn.execute(
        "INSERT INTO telegram_refs (lesson_key, created_at) VALUES (?1, ?2)",
        params![occ_id, Utc::now().to_rfc3339()],
    );
    conn.last_insert_rowid()
}

fn resolve_ref(conn: &Connection, ref_id: i64) -> Option<String> {
    conn.query_row("SELECT lesson_key FROM telegram_refs WHERE id = ?1", params![ref_id], |r| r.get(0)).ok()
}

pub fn sent_mark(conn: &Connection, key: &str) -> Result<bool, String> {
    let n = conn
        .execute(
            "INSERT OR IGNORE INTO telegram_sent (key, sent_at) VALUES (?1, ?2)",
            params![key, Utc::now().to_rfc3339()],
        )
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

pub fn day_occurrences(conn: &Connection, date: chrono::NaiveDate) -> Result<Vec<occurrences::Occ>, String> {
    let tz = occurrences::timezone(conn);
    occurrences::collect(conn, tz, date, date)
}

#[derive(Deserialize)]
pub struct CallbackData {
    pub a: String,
    pub r: Option<i64>,
    pub v: Option<String>,
    /// Message kind: `"d"` marks buttons of a multi-lesson day list.
    pub k: Option<String>,
}

pub fn parse_callback(data: &str) -> Option<CallbackData> {
    // Legacy JSON form (buttons sent before the compact encoding).
    if data.starts_with('{') {
        return serde_json::from_str(data).ok();
    }
    // Compact pipe form: `a:c|r:2|k:d|v:next` — tag before the first colon,
    // value is the rest (may itself contain colons, e.g. lesson keys).
    let (mut a, mut r, mut v, mut k) = (None, None, None, None);
    for part in data.split('|') {
        if let Some((tag, val)) = part.split_once(':') {
            match tag {
                "a" => a = Some(val.to_string()),
                "r" => r = val.parse().ok(),
                "v" => v = Some(val.to_string()),
                "k" => k = Some(val.to_string()),
                _ => {}
            }
        }
    }
    a.map(|a| CallbackData { a, r, v, k })
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact_cb_roundtrip() {
        // Legacy JSON still parses.
        let cb = super::parse_callback(r#"{"a":"c","r":2,"k":"d"}"#).unwrap();
        assert_eq!(cb.a, "c");
        assert_eq!(cb.r, Some(2));
        assert_eq!(cb.k.as_deref(), Some("d"));
        // Compact pipe form parses identically; values may contain colons.
        let cb = super::parse_callback("a:c|r:2|k:d|v:12:30").unwrap();
        assert_eq!(cb.a, "c");
        assert_eq!(cb.r, Some(2));
        assert_eq!(cb.k.as_deref(), Some("d"));
        assert_eq!(cb.v.as_deref(), Some("12:30"));
        // Garbage is not a callback.
        assert!(super::parse_callback("noop").is_none());
    }
}
