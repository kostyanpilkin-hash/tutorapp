//! Клиент синхронизации в приложении: фоновый цикл и команды.
//! Механика обмена — в tutor-sync; здесь — время жизни и оболочка.
use crate::db::AppState;
use rusqlite::Connection;
use serde::Serialize;
use std::sync::Mutex;

/// Открытие отдельного соединения для фоновой синхронизации — как у бота:
/// журналирование и каскады обязаны совпадать с остальными писателями,
/// а длинное применение пачки не должно блокировать UI на общем соединении.
fn open_sync_conn() -> Result<Connection, String> {
    let conn = Connection::open(crate::db::db_path()).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA busy_timeout=5000; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
    )
    .map_err(|e| e.to_string())?;
    Ok(conn)
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct SyncStatus {
    pub enabled: bool,
    pub host_url: Option<String>,
    pub last_sync_at: Option<String>,
    pub last_sync_error: Option<String>,
    pub unseen_overwrites: i64,
    pub device_id: String,
}

pub fn read_status(conn: &Connection) -> Result<SyncStatus, String> {
    let g = |k: &str| tutor_sync::client::meta_get(conn, k);
    let unseen: i64 = conn
        .query_row("SELECT COUNT(*) FROM _overwrites WHERE seen = 0", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;
    let host_url = g("host_url").filter(|u| !u.is_empty());
    Ok(SyncStatus {
        enabled: host_url.is_some(),
        host_url,
        last_sync_at: g("last_sync_at"),
        last_sync_error: g("last_sync_error"),
        unseen_overwrites: unseen,
        device_id: g("device_id").unwrap_or_default(),
    })
}

pub fn set_host(conn: &Connection, url: &str) -> Result<(), String> {
    tutor_sync::client::meta_set(conn, "host_url", url.trim().trim_end_matches('/'))
}

pub fn clear_host(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM _sync_meta WHERE key = 'host_url'", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[derive(Serialize, Debug, Clone)]
pub struct OverwriteEntry {
    pub id: String,
    pub table_name: String,
    pub row_id: String,
    pub loser_json: String,
    pub winner_json: String,
    pub created_at: String,
    pub seen: bool,
}

pub fn read_overwrites(conn: &Connection) -> Result<Vec<OverwriteEntry>, String> {
    let mut st = conn
        .prepare("SELECT id, table_name, row_id, loser_json, winner_json, created_at, seen FROM _overwrites ORDER BY created_at DESC, rowid DESC")
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map([], |r| {
            Ok(OverwriteEntry {
                id: r.get(0)?,
                table_name: r.get(1)?,
                row_id: r.get(2)?,
                loser_json: r.get(3)?,
                winner_json: r.get(4)?,
                created_at: r.get(5)?,
                seen: r.get::<_, i64>(6)? != 0,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Общий замок прогонов: фоновый цикл и ручная кнопка никогда не бегут
/// одновременно — иначе два push одной очереди устроили бы гонку водоразделов.
fn run_lock() -> &'static tokio::sync::Mutex<()> {
    static L: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    L.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Один прогон под общим замком на переданном соединении.
/// Хост не настроен — не ошибка, а пустой отчёт: цикл просто спит дальше.
async fn run_sync_serialized(db: &Mutex<Connection>) -> Result<tutor_sync::SyncReport, String> {
    let host = {
        let conn = db.lock().map_err(|e| e.to_string())?;
        tutor_sync::client::meta_get(&conn, "host_url").filter(|u| !u.trim().is_empty())
    };
    let Some(host) = host else {
        return Ok(tutor_sync::SyncReport::default());
    };
    let _guard = run_lock().lock().await;
    tutor_sync::sync_once(db, &host).await
}

/// Фоновый цикл: собственное соединение (UI не блокируется), ритм — по
/// правилам next_delay, ошибки не смертельны — хост может спать или быть
/// выключенным, это норма жизни локального обмена.
pub fn start_sync_loop() {
    tauri::async_runtime::spawn(async move {
        let conn = match open_sync_conn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("sync loop: no connection: {e}");
                return;
            }
        };
        let db = Mutex::new(conn);
        let mut backoff = std::time::Duration::from_secs(5);
        loop {
            let r = run_sync_serialized(&db).await;
            let (sleep, nb) = tutor_sync::next_delay(&r, backoff);
            backoff = nb;
            if !sleep.is_zero() {
                tokio::time::sleep(sleep).await;
            }
        }
    });
}

// ---------- команды ----------

#[tauri::command]
pub fn sync_status(state: tauri::State<AppState>) -> Result<SyncStatus, String> {
    state.pool.with_conn(read_status)
}

#[tauri::command]
pub fn set_sync_host(state: tauri::State<AppState>, url: String) -> Result<(), String> {
    state.pool.with_conn(|c| set_host(c, &url))
}

#[tauri::command]
pub fn disable_sync(state: tauri::State<AppState>) -> Result<(), String> {
    state.pool.with_conn(clear_host)
}

#[tauri::command]
pub async fn sync_now(
    _state: tauri::State<'_, AppState>,
) -> Result<tutor_sync::SyncReport, String> {
    // Свежое короткое соединение: ручной прогон редок, а держать постоянное
    // второе соединение ради него незачем. Замок общий — цикл подождёт.
    let conn = open_sync_conn()?;
    let db = Mutex::new(conn);
    run_sync_serialized(&db).await
}

#[tauri::command]
pub fn list_overwrites(state: tauri::State<AppState>) -> Result<Vec<OverwriteEntry>, String> {
    state.pool.with_conn(read_overwrites)
}

#[tauri::command]
pub fn restore_overwrite(state: tauri::State<AppState>, id: String) -> Result<(), String> {
    state.pool.with_conn(|c| tutor_sync::restore_loser(c, &id))
}

#[tauri::command]
pub fn mark_overwrites_seen(state: tauri::State<AppState>) -> Result<(), String> {
    state.pool.with_conn(|c| {
        c.execute("UPDATE _overwrites SET seen = 1 WHERE seen = 0", [])
            .map_err(|e| e.to_string())?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&c).unwrap();
        c
    }

    #[test]
    fn code_resp_accepts_iso_and_epoch_expiry() {
        let iso: CodeResp = serde_json::from_str(
            r#"{"code":"C1","expires_at":"2026-12-30T17:56:03.056Z","ok":true}"#,
        )
        .unwrap();
        assert!(iso.expires_at > 0);
        let num: CodeResp =
            serde_json::from_str(r#"{"code":"C1","expires_at":1767198900,"ok":true}"#).unwrap();
        assert_eq!(num.expires_at, 1767198900);
    }

    #[test]
    fn cloud_base_strips_api_v1_suffix() {
        assert_eq!(
            cloud_base("https://host.example/api/v1"),
            "https://host.example"
        );
        assert_eq!(
            cloud_base("https://host.example/api/v1/"),
            "https://host.example"
        );
        assert_eq!(cloud_base("https://host.example"), "https://host.example");
    }

    #[test]
    fn status_reflects_meta_and_unseen() {
        let c = conn();
        let s = read_status(&c).unwrap();
        assert!(!s.enabled, "без host_url обмен выключен");
        assert!(!s.device_id.is_empty(), "device_id чеканится миграцией");
        assert_eq!(s.unseen_overwrites, 0);
        set_host(&c, "http://127.0.0.1:4571/").unwrap();
        let s = read_status(&c).unwrap();
        assert!(s.enabled);
        assert_eq!(
            s.host_url.as_deref(),
            Some("http://127.0.0.1:4571"),
            "хвостовой слеш срезан"
        );
        c.execute(
            "INSERT INTO _overwrites (id, table_name, row_id, loser_json, winner_json, created_at) VALUES ('o1', 'students', 's1', '{}', '{}', '1')",
            [],
        )
        .unwrap();
        assert_eq!(read_status(&c).unwrap().unseen_overwrites, 1);
    }

    #[test]
    fn disable_clears_host() {
        let c = conn();
        set_host(&c, "http://x").unwrap();
        clear_host(&c).unwrap();
        assert!(!read_status(&c).unwrap().enabled);
    }

    #[test]
    fn overwrites_listed_newest_first() {
        let c = conn();
        for (id, ts) in [("o1", "2026-01-01"), ("o2", "2026-01-02")] {
            c.execute(
                "INSERT INTO _overwrites (id, table_name, row_id, loser_json, winner_json, created_at) VALUES (?1, 'students', 's1', '{}', '{}', ?2)",
                rusqlite::params![id, ts],
            )
            .unwrap();
        }
        let list = read_overwrites(&c).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "o2", "свежие первыми");
        assert!(!list[0].seen);
    }

    #[tokio::test]
    async fn run_lock_is_shared() {
        // Механика одного замка: занятый guard исключает второй прогон.
        let guard = run_lock().lock().await;
        assert!(
            run_lock().try_lock().is_err(),
            "второй прогон ждёт, а не дублирует"
        );
        drop(guard);
        assert!(run_lock().try_lock().is_ok());
    }
}

// ---------- ключи доступа к боту (облачные чаты) ----------

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct TgChatEntry {
    pub chat_id: i64,
    pub role: String,
    pub student_id: Option<String>,
    pub lang: String,
}

/// host_url + host_token для вызовов облачного API из приложения.
fn cloud_creds(conn: &Connection) -> Result<(String, String), String> {
    let url = tutor_sync::client::meta_get(conn, "host_url").filter(|u| !u.trim().is_empty());
    let token = tutor_sync::client::meta_get(conn, "host_token").filter(|t| !t.trim().is_empty());
    match (url, token) {
        (Some(u), Some(t)) => Ok((u.trim_end_matches('/').to_string(), t)),
        _ => Err("Облако не настроено".to_string()),
    }
}

fn cloud_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

/// host_url может заканчиваться на `/api/v1` (sync-клиент лепит `/push`
/// прямо к нему) — для чатовых вызовов суффикс убираем, чтобы не было
/// двойного `/api/v1/api/v1/...`.
fn cloud_base(url: &str) -> &str {
    let u = url.trim_end_matches('/');
    u.strip_suffix("/api/v1").unwrap_or(u)
}

async fn cloud_call<T: serde::de::DeserializeOwned>(
    conn: &Mutex<Connection>,
    method: reqwest::Method,
    path: &str,
    body: Option<serde_json::Value>,
) -> Result<T, String> {
    let (url, token) = {
        let c = conn.lock().map_err(|e| e.to_string())?;
        cloud_creds(&c)?
    };
    let mut req = cloud_client()?
        .request(method, format!("{}{path}", cloud_base(&url)))
        .bearer_auth(token);
    if let Some(b) = body {
        req = req.json(&b);
    }
    let resp = req.send().await.map_err(|e| e.without_url().to_string())?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("облако ответило {status}: {text}"));
    }
    serde_json::from_str(&text).map_err(|e| format!("{e}: {text}"))
}

#[derive(serde::Deserialize)]
struct ChatsResp {
    chats: Vec<TgChatEntry>,
}

#[tauri::command]
pub async fn tg_chats(_state: tauri::State<'_, AppState>) -> Result<Vec<TgChatEntry>, String> {
    let conn = open_sync_conn()?;
    let resp: ChatsResp = cloud_call(
        &Mutex::new(conn),
        reqwest::Method::GET,
        "/api/v1/chats",
        None,
    )
    .await?;
    Ok(resp.chats)
}

#[derive(serde::Deserialize)]
struct CodeResp {
    code: String,
    #[serde(deserialize_with = "de_epoch_secs")]
    expires_at: i64,
}

/// Облако отдаёт момент истечения ISO-строкой (`2026-12-30T17:56:03.056Z`),
/// но на всякий случай принимаем и unix-секунды.
fn de_epoch_secs<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    use serde::de::Error;
    use serde::Deserialize as _;
    let v = serde_json::Value::deserialize(d)?;
    match v {
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| D::Error::custom("expires_at не число")),
        serde_json::Value::String(s) => chrono::DateTime::parse_from_rfc3339(&s)
            .map(|t| t.timestamp())
            .map_err(|e| D::Error::custom(format!("expires_at не RFC3339: {e}"))),
        _ => Err(D::Error::custom("expires_at не строка и не число")),
    }
}

#[derive(serde::Serialize)]
pub struct TgChatCode {
    pub code: String,
    pub expires_at: i64,
}

/// Выдать ключ привязки ученику/родителю. Живёт 10 минут.
#[tauri::command]
pub async fn tg_chat_code(
    _state: tauri::State<'_, AppState>,
    role: String,
    student_id: Option<String>,
) -> Result<TgChatCode, String> {
    let conn = open_sync_conn()?;
    let resp: CodeResp = cloud_call(
        &Mutex::new(conn),
        reqwest::Method::POST,
        "/api/v1/chats/codes",
        Some(serde_json::json!({ "role": role, "student_id": student_id })),
    )
    .await?;
    Ok(TgChatCode {
        code: resp.code,
        expires_at: resp.expires_at,
    })
}

/// Привязан ли к ученику чат родителя. Любой сбой облака — None:
/// вызывающий код тогда работает по-старому, локально.
pub(crate) async fn parent_chat_linked(student_id: &str) -> bool {
    let Ok(conn) = open_sync_conn() else {
        return false;
    };
    let resp: Result<ChatsResp, _> = cloud_call(
        &Mutex::new(conn),
        reqwest::Method::GET,
        "/api/v1/chats",
        None,
    )
    .await;
    resp.map(|r| {
        r.chats
            .iter()
            .any(|c| c.role == "parent" && c.student_id.as_deref() == Some(student_id))
    })
    .unwrap_or(false)
}

/// Ручное напоминание об оплате через облако: облачный бот шлёт текст
/// родителю и копию владельцу (либо только владельцу — решает сервер).
pub(crate) async fn cloud_send_remind(student_id: &str) -> Result<(), String> {
    let conn = open_sync_conn()?;
    let _: serde_json::Value = cloud_call(
        &Mutex::new(conn),
        reqwest::Method::POST,
        "/api/v1/chats/remind",
        Some(serde_json::json!({ "student_id": student_id })),
    )
    .await?;
    Ok(())
}

#[tauri::command]
pub async fn tg_chat_revoke(
    _state: tauri::State<'_, AppState>,
    chat_id: i64,
) -> Result<(), String> {
    let conn = open_sync_conn()?;
    let _: serde_json::Value = cloud_call(
        &Mutex::new(conn),
        reqwest::Method::DELETE,
        &format!("/api/v1/chats/{chat_id}"),
        None,
    )
    .await?;
    Ok(())
}
