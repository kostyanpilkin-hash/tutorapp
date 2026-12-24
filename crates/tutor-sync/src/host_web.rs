//! HTTP-обёртка глупой ленты: `/push` и `/pull` поверх host.rs.
//! Живёт в библиотеке, а не в бинаре — чтобы интеграционные тесты клиента
//! поднимали настоящий хост в процессе на свободном порту. Бинарь
//! `tutor-sync-host` — тонкая обёртка над `host_router`.
use crate::apply::Change;
use crate::host::{host_epoch, pull_entries, push_entries, StoredChange};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Json,
    routing::{get, post},
    Router,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

pub type SharedHostDb = Arc<Mutex<Connection>>;

#[derive(Deserialize)]
pub struct PushBody {
    pub device_id: String,
    pub entries: Vec<Change>,
}

#[derive(Serialize)]
pub struct PushReply {
    pub accepted: usize,
}

#[derive(Deserialize)]
pub struct PullQuery {
    pub since: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct PullReply {
    pub changes: Vec<StoredChange>,
    pub max_seq: i64,
    pub has_more: bool,
    /// Эпоха ленты: пересозданная база хоста — другая семья, клиенты
    /// перечитывают всё с нуля под сверку.
    pub epoch: String,
}

async fn push(State(db): State<SharedHostDb>, Json(body): Json<PushBody>) -> Result<Json<PushReply>, (StatusCode, String)> {
    let conn = db.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "блокировка базы".to_string()))?;
    let accepted = push_entries(&conn, &body.device_id, &body.entries).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(PushReply { accepted }))
}

async fn pull(State(db): State<SharedHostDb>, Query(q): Query<PullQuery>) -> Result<Json<PullReply>, (StatusCode, String)> {
    let conn = db.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "блокировка базы".to_string()))?;
    let since = q.since.unwrap_or(0);
    let limit = q.limit.unwrap_or(500).min(5000);
    let (changes, max_seq, has_more) =
        pull_entries(&conn, since, limit).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let epoch = host_epoch(&conn).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(PullReply { changes, max_seq, has_more, epoch }))
}

/// Роутер хоста. Для обслуживания с реальным peer-адресом не нужен никакой
/// ConnectInfo: хост слушает только loopback, сама природа сети — фильтр.
pub fn host_router(db: SharedHostDb) -> Router {
    Router::new().route("/push", post(push)).route("/pull", get(pull)).with_state(db)
}
