//! Локальный хост обмена: глупый упорядоченный лог на 127.0.0.1:4571.
//! Ничего не знает о доменных таблицах и правилах LWW — принимает изменения
//! устройств в ленту и отдаёт её в порядке прибытия. Сходимость обеспечивают
//! детерминированные правила применения на клиентах (крейт tutor-sync).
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
use tutor_sync::{create_host_schema, host_epoch, pull_entries, push_entries, Change, StoredChange};

type Shared = Arc<Mutex<Connection>>;

#[derive(Deserialize)]
struct PushBody {
    device_id: String,
    entries: Vec<Change>,
}

#[derive(Serialize)]
struct PushReply {
    accepted: usize,
}

#[derive(Deserialize)]
struct PullQuery {
    since: Option<i64>,
    limit: Option<i64>,
}

#[derive(Serialize)]
struct PullReply {
    changes: Vec<StoredChange>,
    max_seq: i64,
    has_more: bool,
    /// Эпоха ленты: пересозданная база хоста — другая семья, клиенты
    /// перечитывают всё с нуля под сверку.
    epoch: String,
}

async fn push(State(db): State<Shared>, Json(body): Json<PushBody>) -> Result<Json<PushReply>, (StatusCode, String)> {
    let conn = db.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "блокировка базы".to_string()))?;
    let accepted = push_entries(&conn, &body.device_id, &body.entries)
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(PushReply { accepted }))
}

async fn pull(State(db): State<Shared>, Query(q): Query<PullQuery>) -> Result<Json<PullReply>, (StatusCode, String)> {
    let conn = db.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "блокировка базы".to_string()))?;
    let since = q.since.unwrap_or(0);
    let limit = q.limit.unwrap_or(500).min(5000);
    let (changes, max_seq, has_more) =
        pull_entries(&conn, since, limit).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let epoch = host_epoch(&conn).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(PullReply { changes, max_seq, has_more, epoch }))
}

fn router(db: Shared) -> Router {
    Router::new().route("/push", post(push)).route("/pull", get(pull)).with_state(db)
}

fn open_db(path: &std::path::Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    create_host_schema(&conn)?;
    Ok(conn)
}

#[tokio::main]
async fn main() {
    let db_path = std::env::var("TUTOR_SYNC_DB").unwrap_or_else(|_| "tutor-sync-host.db".to_string());
    let port: u16 = std::env::var("TUTOR_SYNC_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4571);

    let conn = match open_db(std::path::Path::new(&db_path)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("не удалось открыть базу ленты {db_path}: {e}");
            std::process::exit(1);
        }
    };
    let app = router(Arc::new(Mutex::new(conn)));

    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("порт {port} занят или недоступен: {e}. Другой порт — переменная TUTOR_SYNC_PORT.");
            std::process::exit(1);
        }
    };
    println!("хост обмена слушает http://{addr} (лента: {db_path})");
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("хост остановлен с ошибкой: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tutor_sync::Op;

    fn test_db() -> Shared {
        let conn = Connection::open_in_memory().unwrap();
        create_host_schema(&conn).unwrap();
        Arc::new(Mutex::new(conn))
    }

    fn sample_change(device: &str, client_seq: i64, row: &str) -> Change {
        Change {
            device_id: device.to_string(),
            client_seq,
            table_name: "students".to_string(),
            row_id: row.to_string(),
            op: Op::Upsert,
            version: 1,
            base_version: 0,
            row_json: Some(serde_json::json!({"id": row, "name": "Иван", "version": 1})),
        }
    }

    #[tokio::test]
    async fn http_push_pull_round_trip() {
        // Поднимаем настоящий сервер на ephemeral-порту.
        let listener = tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = router(test_db());
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");

        // push двух записей
        let body = serde_json::json!({
            "device_id": "dev-a",
            "entries": [sample_change("dev-a", 1, "s1"), sample_change("dev-a", 2, "s2")]
        });
        let reply: serde_json::Value =
            client.post(format!("{base}/push")).json(&body).send().await.unwrap().json().await.unwrap();
        assert_eq!(reply["accepted"], 2);

        // повторный push — ack без дублей
        let reply: serde_json::Value =
            client.post(format!("{base}/push")).json(&body).send().await.unwrap().json().await.unwrap();
        assert_eq!(reply["accepted"], 0);

        // pull отдаёт ленту по порядку
        let reply: serde_json::Value =
            client.get(format!("{base}/pull?since=0&limit=100")).send().await.unwrap().json().await.unwrap();
        let changes = reply["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0]["row_id"], "s1");
        assert_eq!(changes[1]["row_id"], "s2");
        assert_eq!(reply["has_more"], false);
        assert!(reply["max_seq"].as_i64().unwrap() > 0);
        assert!(reply["epoch"].as_str().map(|s| !s.is_empty()).unwrap_or(false), "эпоха в ответе");

        // since отсекает виденное
        let first_seq = changes[0]["seq"].as_i64().unwrap();
        let reply: serde_json::Value = client
            .get(format!("{base}/pull?since={first_seq}&limit=100"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(reply["changes"].as_array().unwrap().len(), 1);

        // чужая подпись в пачке — 400
        let bad = serde_json::json!({
            "device_id": "dev-a",
            "entries": [sample_change("dev-b", 9, "s9")]
        });
        let status = client.post(format!("{base}/push")).json(&bad).send().await.unwrap().status();
        assert_eq!(status, reqwest::StatusCode::BAD_REQUEST);
    }
}
