//! Клиентский обмен с глупым хостом: push очереди → pull ленты → применение.
//! Без Tauri — тестируется против настоящего хоста, поднятого в процессе.
//!
//! Дисциплина водоразделов (каждая — с расчётом на падение посередине):
//! - push подтверждён → `mark_pushed`; грохнулись до отметки — повторная
//!   посылка, хост дедуплицирует по (устройство, номер записи);
//! - страница pull применена → `last_seq` двигается; грохнулись до записи —
//!   страница приедет повторно, применение идемпотентно.
//!
//! Мутекс базы никогда не удерживается через await: каждый шаг с базой —
//! короткая синхронная секция между сетевыми вызовами.
use crate::apply::Change;
use crate::queue::{apply_batch, collect_outbox, mark_pushed};
use rusqlite::Connection;
use serde::Deserialize;
use std::sync::Mutex;
use std::time::Duration;

/// Общий сетевой таймаут — уснувший хост не должен повесить цикл навсегда.
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// Размер пачки push и страницы pull.
const BATCH: i64 = 500;

pub const IDLE: Duration = Duration::from_secs(10);
pub const MAX_BACKOFF: Duration = Duration::from_secs(120);

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct SyncReport {
    pub pushed: usize,
    pub pulled: usize,
    pub has_more: bool,
}

/// Интервалы цикла (по образцу «Финансов»): активный прогон повторяется
/// немедленно, пустой — через IDLE, ошибка — с backoff до MAX_BACKOFF.
/// Чистая функция: (пауза перед следующей попыткой, новый backoff).
pub fn next_delay(r: &Result<SyncReport, String>, backoff: Duration) -> (Duration, Duration) {
    match r {
        Ok(rep) if rep.has_more || rep.pulled > 0 || rep.pushed > 0 => (Duration::ZERO, IDLE),
        Ok(_) => (IDLE, IDLE),
        Err(_) => (backoff, (backoff * 2).min(MAX_BACKOFF)),
    }
}

pub fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM _sync_meta WHERE key = ?1", [key], |r| r.get(0)).ok()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO _sync_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
        rusqlite::params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn meta_del(conn: &Connection, key: &str) {
    let _ = conn.execute("DELETE FROM _sync_meta WHERE key = ?1", [key]);
}

#[derive(Deserialize)]
struct PullReplyWire {
    changes: Vec<crate::host::StoredChange>,
    max_seq: i64,
    has_more: bool,
    #[serde(default)]
    epoch: String,
}

fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Один обмен с хостом. Ошибка запоминается в `_sync_meta.last_sync_error`,
/// успех её очищает и пишет `last_sync_at` — даже пустой, как в «Финансах».
pub async fn sync_once(db: &Mutex<Connection>, host: &str) -> Result<SyncReport, String> {
    match sync_once_inner(db, host).await {
        Ok(rep) => {
            if let Ok(conn) = db.lock() {
                let _ = meta_set(&conn, "last_sync_at", &now_iso());
                meta_del(&conn, "last_sync_error");
            }
            Ok(rep)
        }
        Err(e) => {
            if let Ok(conn) = db.lock() {
                let _ = meta_set(&conn, "last_sync_error", &e);
            }
            Err(e)
        }
    }
}


/// Эпоха ленты пересоздана — принимаем новую: водораздел в ноль, флаг
/// сверки, таблица сверки сброшена. Одинаково применяется и при ответе
/// pull, и при 409 на push.
fn adopt_epoch(conn: &Connection, epoch: &str) -> Result<(), String> {
    if epoch.is_empty() {
        return Ok(());
    }
    match meta_get(conn, "sync_epoch") {
        // Первое знакомство с лентой: просто запомнить — сверка нужна,
        // только если у нас была ДРУГАЯ эпоха (пересозданная семья).
        None => meta_set(conn, "sync_epoch", epoch),
        Some(stored) if stored == epoch => Ok(()),
        Some(_) => {
            meta_set(conn, "sync_epoch", epoch)?;
            meta_set(conn, "last_seq", "0")?;
            meta_set(conn, "sync_reconcile", "1")?;
            let _ = conn.execute_batch("DROP TABLE IF EXISTS _sync_seen");
            Ok(())
        }
    }
}

/// Облачные ключи из `_sync_meta`: токен устройства и известная эпоха.
/// На LAN-хосте оба отсутствуют — поведение прежнее, заголовки не шлются.
fn cloud_keys(conn: &Connection) -> (Option<String>, Option<String>) {
    let token = meta_get(conn, "host_token").filter(|t| !t.trim().is_empty());
    let epoch = meta_get(conn, "sync_epoch").filter(|e| !e.is_empty());
    (token, epoch)
}

fn cloud_headers(
    req: reqwest::RequestBuilder,
    token: &Option<String>,
    epoch: &Option<String>,
) -> reqwest::RequestBuilder {
    let req = match token {
        Some(t) => req.bearer_auth(t),
        None => req,
    };
    match epoch {
        Some(e) => req.header("x-sync-epoch", e),
        None => req,
    }
}

async fn sync_once_inner(db: &Mutex<Connection>, host: &str) -> Result<SyncReport, String> {
    let http = reqwest::Client::builder().timeout(HTTP_TIMEOUT).build().map_err(|e| e.to_string())?;
    let host = host.trim_end_matches('/');

    // --- 1. Push исходящей очереди ---
    let (device_id, entries) = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        let device_id = meta_get(&conn, "device_id").ok_or("нет device_id — база не мигрирована")?;
        let entries = collect_outbox(&conn, &device_id, BATCH)?;
        (device_id, entries)
    };
    let mut pushed = 0usize;
    let mut has_more_outbox = false;
    if !entries.is_empty() {
        let watermark = entries.iter().map(|e| e.client_seq).max().unwrap_or(0);
        let (token, epoch) = {
            let conn = db.lock().map_err(|e| e.to_string())?;
            cloud_keys(&conn)
        };
        let count = entries.len();
        let resp = cloud_headers(
            http.post(format!("{host}/push"))
                .json(&serde_json::json!({"device_id": device_id, "entries": entries})),
            &token,
            &epoch,
        )
        .send()
        .await
        .map_err(|e| format!("хост недоступен: {}", without_url(e)))?;
        let status = resp.status();
        if status == reqwest::StatusCode::CONFLICT {
            // Лента на сервере пересоздана (или мы к ней ещё не привязаны):
            // принимаем эпоху из тела и идём читать — очередь осталась
            // нетронутой и уедет позже с верной эпохой, сверка дошлёт всё.
            #[derive(Deserialize)]
            struct EpochErr {
                #[serde(default)]
                epoch: String,
            }
            let body_epoch = resp.json::<EpochErr>().await.map(|b| b.epoch).unwrap_or_default();
            let conn = db.lock().map_err(|e| e.to_string())?;
            adopt_epoch(&conn, &body_epoch)?;
        } else if !status.is_success() {
            return Err(format!("push отклонён хостом: {status}"));
        } else {
            pushed = count;
            let conn = db.lock().map_err(|e| e.to_string())?;
            mark_pushed(&conn, watermark)?;
        }
        // Если в очереди осталось ещё (пачка ограничена BATCH), цикл должен
        // повториться немедленно, а не ждать следующего тика. После 409
        // очередь нетронута — подсчёт скажет правду и обмен повторится.
        let conn = db.lock().map_err(|e| e.to_string())?;
        let rest: i64 = conn
            .query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        has_more_outbox = rest > 0;
    }

    // --- 2. Pull ленты страницами ---
    let mut pulled = 0usize;
    loop {
        let since = {
            let conn = db.lock().map_err(|e| e.to_string())?;
            meta_get(&conn, "last_seq").and_then(|v| v.parse().ok()).unwrap_or(0)
        };
        let (token, epoch) = {
            let conn = db.lock().map_err(|e| e.to_string())?;
            cloud_keys(&conn)
        };
        let resp = cloud_headers(
            http.get(format!("{host}/pull?since={since}&limit={BATCH}")),
            &token,
            &epoch,
        )
        .send()
        .await
        .map_err(|e| format!("хост недоступен: {}", without_url(e)))?;
        if resp.status() == reqwest::StatusCode::CONFLICT {
            // Тот же контракт, что у push: эпоха в теле. adopt_epoch обнулит
            // водораздел и поднимет сверку — следующий виток цикла
            // перечитает ленту с начала уже с верной эпохой.
            #[derive(Deserialize)]
            struct EpochErr {
                #[serde(default)]
                epoch: String,
            }
            let body_epoch = resp
                .json::<EpochErr>()
                .await
                .map(|b| b.epoch)
                .unwrap_or_default();
            if body_epoch.is_empty() {
                return Err("pull отклонён хостом: 409 без эпохи".to_string());
            }
            let conn = db.lock().map_err(|e| e.to_string())?;
            adopt_epoch(&conn, &body_epoch)?;
            continue;
        }
        if !resp.status().is_success() {
            return Err(format!("pull отклонён хостом: {}", resp.status()));
        }
        let body: PullReplyWire = resp.json().await.map_err(|e| e.to_string())?;

        // Эпоха: лента пересоздана — это другая семья с чужой нумерацией.
        // Страница, вычитанная по старому водоразделу, в новой семье не значит
        // ничего: водораздел в ноль, флаг сверки, перечитываем с начала.
        {
            let conn = db.lock().map_err(|e| e.to_string())?;
            if !body.epoch.is_empty() {
                let mismatch = matches!(meta_get(&conn, "sync_epoch"), Some(stored) if stored != body.epoch);
                adopt_epoch(&conn, &body.epoch)?;
                if mismatch {
                    continue; // since перечитается нулём — лента с начала
                }
            }
        }

        let changes: Vec<Change> = body.changes.iter().map(|c| c.to_change()).collect();
        // В отчёте считаем только чужие: свои записи возвращаются эхом по
        // самой природе общей ленты и тихо пропускаются применением — они
        // шум в метрике, а не событие.
        let count = changes.iter().filter(|c| c.device_id != device_id).count();
        {
            let conn = db.lock().map_err(|e| e.to_string())?;
            let reconciling = meta_get(&conn, "sync_reconcile").as_deref() == Some("1");
            if reconciling {
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS _sync_seen (
                        table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                        PRIMARY KEY (table_name, row_id)) WITHOUT ROWID",
                )
                .map_err(|e| e.to_string())?;
                for ch in &changes {
                    conn.execute(
                        "INSERT OR IGNORE INTO _sync_seen (table_name, row_id) VALUES (?1, ?2)",
                        rusqlite::params![ch.table_name, ch.row_id],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            apply_batch(&conn, &device_id, &changes)?;
            // Водораздел — после успешного применения.
            meta_set(&conn, "last_seq", &body.max_seq.to_string())?;
            if reconciling && !body.has_more {
                reconcile_sweep(&conn)?;
            }
        }
        pulled += count;
        if !body.has_more {
            break;
        }
    }

    Ok(SyncReport { pushed, pulled, has_more: has_more_outbox })
}

/// Финал сверки семьи: живые локальные строки, которых лента так и не
/// прислала, ставятся в исходящую очередь — они вернут себя в семью ближайшим
/// push-ем. Надгробия не досылаются: удаления едут лентой как delete-записи.
/// Сверка снимает за собой и таблицу, и флаг — до полной чистоты.
fn reconcile_sweep(conn: &Connection) -> Result<(), String> {
    use crate::queue::enqueue_existing;
    use crate::rows::live_row_ids;
    let mut seen = std::collections::HashSet::new();
    {
        let mut st = conn.prepare("SELECT table_name, row_id FROM _sync_seen").map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
        for r in rows {
            seen.insert(r.map_err(|e| e.to_string())?);
        }
    }
    // Таблицы, которых в базе нет (миграция ещё не дошла или тестовый стенд),
    // пропускаем: отсутствующая таблица живых строк не даёт, а падение
    // здесь заклинило бы обмен целиком.
    let existing: std::collections::HashSet<String> = {
        let mut st = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").map_err(|e| e.to_string())?;
        let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e: rusqlite::Error| e.to_string())?
    };
    for t in tutor_core::sync_tables::SYNCED_TABLES {
        if !existing.contains(t.name) {
            continue;
        }
        // Порядок досылки тот же, что у посева: у self-FK таблиц родители
        // раньше детей, иначе применение на другом устройстве встанет по FK.
        // Фильтрация по seen порядок не портит: относительное следование
        // сохраняется при вычёркивании.
        let ids: Vec<String> = if tutor_core::sync_tables::SELF_FK.iter().any(|(name, _)| *name == t.name) {
            crate::rows::rows_in_feed_order(conn, t.name)
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        } else {
            live_row_ids(conn, t.name).map_err(|e| e.to_string())?
        };
        for id in ids {
            if !seen.contains(&(t.name.to_string(), id.clone())) {
                enqueue_existing(conn, t.name, &id)?;
            }
        }
    }
    let _ = conn.execute_batch("DROP TABLE IF EXISTS _sync_seen");
    let _ = conn.execute("DELETE FROM _sync_meta WHERE key = 'sync_reconcile'", []);
    Ok(())
}

/// reqwest кладёт url (с потенциально чувствительными параметрами) в текст
/// ошибки — в журнале и статусе он не нужен.
fn without_url(e: reqwest::Error) -> String {
    e.without_url().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::create_schema as create_host_schema;
    use crate::host_web::host_router;
    use std::sync::Arc;

    /// Toy-схема с журнальной механикой, как в queue.rs, плюс `_sync_meta`.
    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE t (id TEXT PRIMARY KEY, name TEXT, version INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE _outbox (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, table_name TEXT NOT NULL,
                row_id TEXT NOT NULL, op TEXT NOT NULL, version INTEGER NOT NULL, created_at TEXT NOT NULL);
             CREATE TABLE _sync_control (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE _sync_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE _tombstones (
                table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                version INTEGER NOT NULL, deleted_at TEXT NOT NULL,
                PRIMARY KEY (table_name, row_id));
             CREATE TABLE _overwrites (
                id TEXT PRIMARY KEY, table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                loser_json TEXT NOT NULL, winner_json TEXT NOT NULL,
                created_at TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0);
             CREATE TRIGGER trg_t_ins AFTER INSERT ON t BEGIN
                INSERT INTO _outbox (table_name, row_id, op, version, created_at)
                SELECT 't', NEW.id, 'upsert', 1, 'now'
                WHERE NOT EXISTS (SELECT 1 FROM _sync_control WHERE key='suppress' AND value='1');
             END;
             CREATE TRIGGER trg_t_upd AFTER UPDATE ON t BEGIN
                UPDATE t SET version = version + 1 WHERE id IS NEW.id
                  AND NOT EXISTS (SELECT 1 FROM _sync_control WHERE key='suppress' AND value='1');
                INSERT INTO _outbox (table_name, row_id, op, version, created_at)
                SELECT 't', NEW.id, 'upsert', NEW.version + 1, 'now'
                WHERE NOT EXISTS (SELECT 1 FROM _sync_control WHERE key='suppress' AND value='1');
             END;
             INSERT INTO _sync_meta (key, value) VALUES ('device_id', 'dev-test');",
        )
        .unwrap();
        c
    }

    /// Настоящий хост на свободном порту в этом же процессе.
    async fn spawn_host() -> String {
        let hconn = Connection::open_in_memory().unwrap();
        create_host_schema(&hconn).unwrap();
        let app = host_router(Arc::new(Mutex::new(hconn)));
        let listener = tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://127.0.0.1:{port}")
    }

    #[test]
    fn next_delay_active_repeats_immediately() {
        let rep = Ok(SyncReport { pushed: 3, pulled: 0, has_more: false });
        let (sleep, _) = next_delay(&rep, Duration::from_secs(5));
        assert!(sleep.is_zero(), "что-то увезли — проверить, нет ли ещё");
    }

    #[test]
    fn next_delay_idle_and_backoff() {
        let rep = Ok(SyncReport::default());
        let (sleep, nb) = next_delay(&rep, Duration::from_secs(5));
        assert_eq!(sleep, IDLE);
        assert_eq!(nb, IDLE, "успех сбрасывает backoff");
        let err: Result<SyncReport, String> = Err("down".into());
        let (sleep, nb) = next_delay(&err, Duration::from_secs(5));
        assert_eq!(sleep, Duration::from_secs(5));
        assert_eq!(nb, Duration::from_secs(10), "ошибка удваивает");
        let (_, nb) = next_delay(&err, Duration::from_secs(200));
        assert_eq!(nb, MAX_BACKOFF, "потолок backoff");
    }

    #[tokio::test]
    async fn error_is_remembered_in_meta() {
        let c = conn();
        let db = Mutex::new(c);
        // Порт 1 — слушать некому, отказ быстрый.
        let r = sync_once(&db, "http://127.0.0.1:1").await;
        assert!(r.is_err());
        let conn = db.lock().unwrap();
        let err = meta_get(&conn, "last_sync_error").unwrap_or_default();
        assert!(!err.is_empty(), "ошибка запомнена для статуса");
        assert!(!err.contains("http"), "адрес в текст ошибки не утёк");
    }

    #[tokio::test]
    async fn empty_cycle_writes_last_sync() {
        let host = spawn_host().await;
        let c = conn();
        let db = Mutex::new(c);
        let rep = sync_once(&db, &host).await.unwrap();
        assert_eq!(rep.pushed, 0);
        assert_eq!(rep.pulled, 0);
        let conn = db.lock().unwrap();
        assert!(meta_get(&conn, "last_sync_at").is_some(), "пустой обмен тоже отмечен");
        assert!(meta_get(&conn, "last_sync_error").is_none());
        assert!(meta_get(&conn, "sync_epoch").is_some(), "эпоха запомнена с первого ответа");
    }

    #[tokio::test]
    async fn toy_row_travels_full_loop() {
        let host = spawn_host().await;
        let a = Mutex::new(conn());
        let b = Mutex::new({
            let c = conn();
            c.execute("UPDATE _sync_meta SET value = 'dev-b' WHERE key = 'device_id'", []).unwrap();
            c
        });
        // Вставка на A журналируется триггером.
        {
            let conn = a.lock().unwrap();
            conn.execute("INSERT INTO t (id, name) VALUES ('r1', 'Иван')", []).unwrap();
        }
        let ra = sync_once(&a, &host).await.unwrap();
        assert_eq!(ra.pushed, 1);
        let rb = sync_once(&b, &host).await.unwrap();
        assert_eq!(rb.pulled, 1);
        let conn = b.lock().unwrap();
        let name: String = conn.query_row("SELECT name FROM t WHERE id = 'r1'", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "Иван", "строка доехала через настоящий хост");
        // Очередь B чиста — применённое чужое не порождает эха.
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
    /// ровно по серверному контракту. Возвращает адрес и базу ленты.
    async fn spawn_cloud() -> (String, std::sync::Arc<Mutex<Connection>>) {
        use axum::{
            extract::{Query, State},
            http::{HeaderMap, StatusCode},
            response::Json,
            routing::{get, post},
            Router,
        };
        use crate::host::{host_epoch, pull_entries, push_entries};
        use crate::host_web::{PullQuery, PushBody};
        use serde_json::json;

        let hconn = Connection::open_in_memory().unwrap();
        create_host_schema(&hconn).unwrap();
        let db = std::sync::Arc::new(Mutex::new(hconn));

        async fn cloud_push(
            State(db): State<std::sync::Arc<Mutex<Connection>>>,
            headers: HeaderMap,
            Json(body): Json<PushBody>,
        ) -> (StatusCode, Json<serde_json::Value>) {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer secret") {
                return (StatusCode::UNAUTHORIZED, Json(json!({})));
            }
            let conn = db.lock().unwrap();
            let epoch = host_epoch(&conn).unwrap();
            let sent = headers.get("x-sync-epoch").and_then(|v| v.to_str().ok());
            if sent != Some(epoch.as_str()) {
                return (StatusCode::CONFLICT, Json(json!({"error": "epoch_mismatch", "epoch": epoch})));
            }
            let accepted = push_entries(&conn, &body.device_id, &body.entries).unwrap();
            (StatusCode::OK, Json(json!({"accepted": accepted})))
        }

        async fn cloud_pull(
            State(db): State<std::sync::Arc<Mutex<Connection>>>,
            headers: HeaderMap,
            Query(q): Query<PullQuery>,
        ) -> (StatusCode, Json<serde_json::Value>) {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer secret") {
                return (StatusCode::UNAUTHORIZED, Json(json!({})));
            }
            let conn = db.lock().unwrap();
            let since = q.since.unwrap_or(0);
            let limit = q.limit.unwrap_or(500).clamp(1, 5000);
            let (changes, max_seq, has_more) = pull_entries(&conn, since, limit).unwrap();
            let epoch = host_epoch(&conn).unwrap();
            (StatusCode::OK, Json(json!({"changes": changes, "max_seq": max_seq, "has_more": has_more, "epoch": epoch})))
        }

        let app = Router::new()
            .route("/push", post(cloud_push))
            .route("/pull", get(cloud_pull))
            .with_state(db.clone());
        let listener = tokio::net::TcpListener::bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0))).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://127.0.0.1:{port}"), db)
    }

    #[test]
    fn reconcile_sweep_reseeds_only_unseen_rows() {
        // Сверка после смены эпохи: очередь давно съедена прошлыми обменами,
        // досылать заново нужно только те живые строки, которых лента хоста
        // не показала. Увиденные — не досылаются, флаг гаснет.
        let c = conn();
        c.execute_batch(
            "CREATE TABLE students (
                id TEXT PRIMARY KEY, name TEXT,
                version INTEGER NOT NULL DEFAULT 1, deleted_at TEXT);
             INSERT INTO students (id, name) VALUES ('s1', 'Иван');
             INSERT INTO students (id, name) VALUES ('s2', 'Мария');
             DELETE FROM _outbox;
             CREATE TABLE _sync_seen (
                table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                PRIMARY KEY (table_name, row_id)) WITHOUT ROWID;
             INSERT INTO _sync_seen (table_name, row_id) VALUES ('students', 's1');",
        )
        .unwrap();
        meta_set(&c, "sync_reconcile", "1").unwrap();

        reconcile_sweep(&c).unwrap();

        let reseeded: Vec<String> = {
            let mut st = c.prepare("SELECT row_id FROM _outbox WHERE table_name = 'students'").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
        };
        assert_eq!(reseeded, vec!["s2".to_string()], "увиденная s1 не досылается, новая s2 — да");
        assert!(meta_get(&c, "sync_reconcile").is_none(), "флаг сверки погашен");
    }

    #[tokio::test]
    async fn cloud_bootstrap_409_adopts_epoch_and_delivers() {
        let (host, feed) = spawn_cloud().await;
        let a = Mutex::new(conn());
        {
            let conn = a.lock().unwrap();
            conn.execute("INSERT INTO t (id, name) VALUES ('r1', 'Иван')", []).unwrap();
            meta_set(&conn, "host_token", "secret").unwrap();
            // Приложение переезжает с LAN-хоста: эпоха чужая, очередь живая.
            meta_set(&conn, "sync_epoch", "lan-epoch").unwrap();
        }
        // Первый цикл: push упирается в 409 — клиент обязан принять эпоху
        // из тела, поднять сверку и дойти до pull, а не умереть с ошибкой.
        let r1 = sync_once(&a, &host).await.unwrap();
        assert_eq!(r1.pushed, 0, "первая посылка отклонена по эпохе — ещё ничего не уехало");
        {
            let conn = a.lock().unwrap();
            let epoch = meta_get(&conn, "sync_epoch");
            assert!(epoch.is_some(), "эпоха принята из тела 409");
            assert_ne!(epoch.as_deref(), Some("lan-epoch"), "LAN-эпоха заменена облачной");
            // Флага сверки здесь уже нет — и это правильно: лента пуста,
            // сверка отработала и погасла внутри того же цикла. Её механику
            // (досылку живых строк) покрывают тесты пересоздания ленты T2.3.
        }
        // Сверка досылает живые строки — второй цикл везёт их с верной эпохой.
        let r2 = sync_once(&a, &host).await.unwrap();
        assert!(r2.pushed >= 1, "строка уехала: {:?}", r2);
        let fconn = feed.lock().unwrap();
        let n: i64 = fconn.query_row("SELECT COUNT(*) FROM _changes", [], |r| r.get(0)).unwrap();
        assert!(n >= 1, "лента облака пополнена");
    }

    #[tokio::test]
    async fn cloud_pull_409_adopts_epoch_and_resyncs() {
        // Переезд на другой облачный инстанс с пустой очередью: первым же
        // делом идёт pull со старой эпохой. Клиент обязан принять новую из
        // тела 409, обнулить водораздел и перечитать — иначе застрянет.
        let (host, feed) = spawn_cloud().await;
        let a = Mutex::new(conn());
        {
            let conn = a.lock().unwrap();
            // Сверка ходит по доменным таблицам — игрушечная t ей не видна,
            // поэтому посев делаем в настоящую таблицу students.
            conn.execute_batch(
                "CREATE TABLE students (
                    id TEXT PRIMARY KEY, name TEXT,
                    version INTEGER NOT NULL DEFAULT 1, deleted_at TEXT);
                 INSERT INTO students (id, name) VALUES ('s1', 'Иван');",
            )
            .unwrap();
            meta_set(&conn, "host_token", "secret").unwrap();
            meta_set(&conn, "sync_epoch", "old-cloud-epoch").unwrap();
            meta_set(&conn, "last_seq", "777").unwrap();
            conn.execute("DELETE FROM _outbox", []).unwrap();
        }
        let r = sync_once(&a, &host).await.unwrap();
        let _ = r;
        {
            let conn = a.lock().unwrap();
            let epoch = meta_get(&conn, "sync_epoch").unwrap();
            assert_ne!(epoch, "old-cloud-epoch", "эпоха заменена из тела 409");
            assert_eq!(
                meta_get(&conn, "last_seq").as_deref(),
                Some("0"),
                "водораздел обнулён — чужая семья нумеруется с нуля"
            );
            // Сверка дослала живые строки в очередь — уедут следующим циклом.
            let reseeded: i64 = conn
                .query_row("SELECT COUNT(*) FROM _outbox WHERE table_name = 'students' AND row_id = 's1'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(reseeded, 1, "живая строка вернулась в очередь после сверки");
        }
        // Следующий цикл везёт строку уже с правильной эпохой.
        let r2 = sync_once(&a, &host).await.unwrap();
        assert!(r2.pushed >= 1, "строка уехала после переезда: {:?}", r2);
        let fconn = feed.lock().unwrap();
        let n: i64 = fconn.query_row("SELECT COUNT(*) FROM _changes", [], |r| r.get(0)).unwrap();
        assert!(n >= 1, "лента нового облака пополнена");
    }

    #[tokio::test]
    async fn cloud_without_token_gets_clear_error() {
        let (host, _feed) = spawn_cloud().await;
        let a = Mutex::new(conn());
        {
            let conn = a.lock().unwrap();
            conn.execute("INSERT INTO t (id, name) VALUES ('r1', 'Иван')", []).unwrap();
        }
        let r = sync_once(&a, &host).await;
        assert!(r.is_err(), "без токена облако отвечает 401 — обмен обязан ошибиться");
        let conn = a.lock().unwrap();
        let err = meta_get(&conn, "last_sync_error").unwrap_or_default();
        assert!(err.contains("401"), "текст честный: {err}");
    }

    #[tokio::test]
    async fn cloud_token_and_epoch_headers_sent() {
        let (host, _feed) = spawn_cloud().await;
        let a = Mutex::new(conn());
        {
            let conn = a.lock().unwrap();
            meta_set(&conn, "host_token", "secret").unwrap();
        }
        // Пустой цикл: outbox пуст — push не зовётся, pull без эпохи —
        // облако обслуживает (discovery) и отвечает эпохой.
        let r = sync_once(&a, &host).await.unwrap();
        assert_eq!(r.pushed + r.pulled, 0);
        let conn = a.lock().unwrap();
        assert!(meta_get(&conn, "last_sync_error").is_none(), "401 быть не должно — токен принят");
    }
}
