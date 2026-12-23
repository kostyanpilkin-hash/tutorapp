//! Sandbox-only test harness: a tiny localhost HTTP server (127.0.0.1:45399)
//! exposing telegram update injection and on-demand job triggering.
//!
//! Active ONLY when `TUTOR_APP_DATA_DIR` is set (spawn() returns early
//! otherwise), so the production instance never exposes it. The server drives
//! the REAL update pipeline (`telegram::handlers::handle_update`) and the real
//! jobs tick, letting automated end-to-end scenarios act as the bot owner
//! without a telegram account.

use axum::{extract::Path, http::StatusCode, routing::post, Router};
use chrono::TimeZone;

pub fn spawn() {
    if std::env::var_os("TUTOR_APP_DATA_DIR").is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let app = Router::new()
            .route("/inject", post(inject))
            .route("/job/{hhmm}", post(run_job));
        match tokio::net::TcpListener::bind("127.0.0.1:45399").await {
            Ok(listener) => {
                if axum::serve(listener, app).await.is_err() {
                    eprintln!("testharness: server stopped");
                }
            }
            Err(e) => eprintln!("testharness: bind 45399 failed: {e}"),
        }
    });
}

fn harness_bot() -> Result<tutor_bot::api::Bot, (StatusCode, String)> {
    let conn = crate::telegram::open_db()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("db: {e}")))?;
    let token = crate::telegram::setting(&conn, "tg_token")
        .ok_or((StatusCode::PRECONDITION_FAILED, "no tg_token".to_string()))?;
    Ok(tutor_bot::api::Bot::new(&token))
}

/// POST /inject — body is a raw telegram Update JSON; fed into the same
/// handler pipeline the poll loop uses.
async fn inject(body: String) -> (StatusCode, String) {
    let update: tutor_bot::api::Update = match serde_json::from_str(&body) {
        Ok(u) => u,
        Err(e) => return (StatusCode::BAD_REQUEST, format!("bad update json: {e}")),
    };
    let bot = match harness_bot() {
        Ok(b) => b,
        Err(e) => return e,
    };
    match crate::telegram::handlers::handle_update(&bot, update).await {
        Ok(()) => (StatusCode::OK, "ok".to_string()),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// POST /job/{hhmm} — run one jobs tick as if "now" were today at hh:mm local
/// (in the app's configured timezone). Triggers digests/reminders on demand.
async fn run_job(Path(hhmm): Path<String>) -> (StatusCode, String) {
    let parts: Vec<&str> = hhmm.split(':').collect();
    let (h, m) = match parts.as_slice() {
        [hs, ms] => match (hs.parse::<u32>(), ms.parse::<u32>()) {
            (Ok(h), Ok(m)) if h < 24 && m < 60 => (h, m),
            _ => return (StatusCode::BAD_REQUEST, "bad hhmm".to_string()),
        },
        _ => return (StatusCode::BAD_REQUEST, "bad hhmm".to_string()),
    };
    let bot = match harness_bot() {
        Ok(b) => b,
        Err(e) => return e,
    };
    let conn = match crate::telegram::open_db() {
        Ok(c) => c,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("db: {e}")),
    };
    let tz = crate::occurrences::timezone(&conn);
    let today = chrono::Utc::now().with_timezone(&tz).date_naive();
    let Some(naive) = today.and_hms_opt(h, m, 30) else {
        return (StatusCode::BAD_REQUEST, "bad time".to_string());
    };
    let Some(local_dt) = tz.from_local_datetime(&naive).single() else {
        return (StatusCode::BAD_REQUEST, "ambiguous time".to_string());
    };
    let as_utc = local_dt.with_timezone(&chrono::Utc);
    match crate::telegram::jobs::tick_once_at(&bot, as_utc).await {
        Ok(()) => (StatusCode::OK, format!("tick at {hhmm}")),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}
