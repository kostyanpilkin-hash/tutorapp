//! Telegram bot client, texts and message building shared by the desktop
//! app and the sync host. No Tauri and no database anywhere in this crate:
//! data arrives as parameters, persistence is injected by the host.

pub mod homework_wizard;
pub mod payremind;
pub mod rich;
pub mod review_wizard;
pub mod api;
pub mod jobs;
pub mod messages;
pub mod texts;

/// Sandbox-only outbox capture: when TUTOR_APP_DATA_DIR is set, every outgoing
/// Bot API payload is appended as a JSON line to `<dir>/outbox.jsonl`, so the
/// test harness can see exactly what the bot sent. Inert in production.
pub fn harness_capture(method: &str, body: &serde_json::Value) {
    let Some(dir) = std::env::var_os("TUTOR_APP_DATA_DIR") else {
        return;
    };
    let line = serde_json::json!({
        "ts": chrono::Utc::now().to_rfc3339(),
        "method": method,
        "body": body,
    });
    let path = std::path::Path::new(&dir).join("outbox.jsonl");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "{}", line);
    }
}
