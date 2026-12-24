//! Глупый упорядоченный лог обмена (Р2 плана): хост не знает ни доменных
//! таблиц, ни правил LWW — он просто хранит изменения всех устройств в
//! порядке прибытия и отдаёт их лентой. Сходимость — свойство
//! детерминированных правил применения на клиентах, которые все видят
//! одну и ту же ленту. Именно такой хост тривиально станет сервером позже.
use crate::apply::{Change, Op};
use rusqlite::Connection;

pub fn create_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _changes (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            device_id TEXT NOT NULL,
            client_seq INTEGER NOT NULL,
            table_name TEXT NOT NULL,
            row_id TEXT NOT NULL,
            op TEXT NOT NULL,
            version INTEGER NOT NULL,
            base_version INTEGER NOT NULL,
            row_json TEXT,
            created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
            UNIQUE(device_id, client_seq)
        )",
    )
    .map_err(|e| e.to_string())?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS _meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
        .map_err(|e| e.to_string())
}

/// Эпоха ленты: чеканится uuid-ом при первом чтении и живёт вместе с базой
/// хоста. Пересозданная лента получает новую эпоху — клиенты по ней узнают,
/// что нумерация началась заново, и перечитывают всё с нуля под сверку
/// (решение Р3 плана T2.3).
pub fn host_epoch(conn: &Connection) -> Result<String, String> {
    conn.execute(
        "INSERT OR IGNORE INTO _meta (key, value) VALUES ('epoch', ?1)",
        [uuid::Uuid::new_v4().to_string()],
    )
    .map_err(|e| e.to_string())?;
    conn.query_row("SELECT value FROM _meta WHERE key = 'epoch'", [], |r| r.get(0))
        .map_err(|e| e.to_string())
}

/// Запись ленты: то же изменение плюс хостовый порядковый номер.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StoredChange {
    pub seq: i64,
    pub device_id: String,
    pub client_seq: i64,
    pub table_name: String,
    pub row_id: String,
    pub op: Op,
    pub version: i64,
    pub base_version: i64,
    pub row_json: Option<serde_json::Value>,
    pub created_at: String,
}

impl StoredChange {
    /// Изменение в форме для применения клиентом — без хостового номера.
    pub fn to_change(&self) -> Change {
        Change {
            device_id: self.device_id.clone(),
            client_seq: self.client_seq,
            table_name: self.table_name.clone(),
            row_id: self.row_id.clone(),
            op: self.op,
            version: self.version,
            base_version: self.base_version,
            row_json: self.row_json.clone(),
        }
    }
}

/// Принимает пачку изменений от устройства. Возвращает число НОВЫХ записей.
/// Дубли (device_id, client_seq) молча пропускаются: повторная посылка после
/// падения посередине — штатная ситуация, ack отдаётся в любом случае.
/// Изменения чужого устройства в пачке отклоняются целиком — писатель
/// подписывает только своё.
pub fn push_entries(conn: &Connection, device_id: &str, entries: &[Change]) -> Result<usize, String> {
    if entries.iter().any(|e| e.device_id != device_id) {
        return Err("пачка подписана не тем устройством".to_string());
    }
    let mut accepted = 0usize;
    for e in entries {
        let op = match e.op {
            Op::Upsert => "upsert",
            Op::Delete => "delete",
        };
        let row_json = e.row_json.as_ref().map(serde_json::to_string).transpose().map_err(|er| er.to_string())?;
        let n = conn
            .execute(
                "INSERT OR IGNORE INTO _changes
                 (device_id, client_seq, table_name, row_id, op, version, base_version, row_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![device_id, e.client_seq, e.table_name, e.row_id, op, e.version, e.base_version, row_json],
            )
            .map_err(|er| er.to_string())?;
        accepted += n;
    }
    Ok(accepted)
}

/// Отдаёт ленту после номера since, не более limit записей, в порядке прибытия.
/// Возвращает (записи, max_seq, has_more): max_seq — номер последней отданной
/// (или сам since, если записей нет), has_more — есть ли что-то за срезом.
pub fn pull_entries(conn: &Connection, since: i64, limit: i64) -> Result<(Vec<StoredChange>, i64, bool), String> {
    let mut st = conn
        .prepare(
            "SELECT seq, device_id, client_seq, table_name, row_id, op, version, base_version, row_json, created_at
             FROM _changes WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(rusqlite::params![since, limit], |r| {
            let op_s: String = r.get(5)?;
            let row_json_s: Option<String> = r.get(8)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                op_s,
                r.get::<_, i64>(6)?,
                r.get::<_, i64>(7)?,
                row_json_s,
                r.get::<_, String>(9)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e: rusqlite::Error| e.to_string())?;

    let mut out = Vec::new();
    for (seq, device_id, client_seq, table_name, row_id, op_s, version, base_version, row_json_s, created_at) in rows {
        let op = match op_s.as_str() {
            "upsert" => Op::Upsert,
            "delete" => Op::Delete,
            other => return Err(format!("неизвестная операция в ленте: {other}")),
        };
        let row_json = row_json_s
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| e.to_string())?;
        out.push(StoredChange { seq, device_id, client_seq, table_name, row_id, op, version, base_version, row_json, created_at });
    }

    let max_seq = out.last().map(|c| c.seq).unwrap_or(since);
    let has_more: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM _changes WHERE seq > ?1)", [max_seq], |r| r.get(0))
        .map_err(|e: rusqlite::Error| e.to_string())?;
    Ok((out, max_seq, has_more))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create_schema(&conn).unwrap();
        conn
    }

    fn change(device: &str, client_seq: i64, row: &str, version: i64) -> Change {
        Change {
            device_id: device.to_string(),
            client_seq,
            table_name: "students".to_string(),
            row_id: row.to_string(),
            op: Op::Upsert,
            version,
            base_version: version - 1,
            row_json: Some(serde_json::json!({"id": row, "name": "Иван", "version": version})),
        }
    }

    #[test]
    fn epoch_is_minted_once_and_stable() {
        let conn = db();
        let e1 = host_epoch(&conn).unwrap();
        let e2 = host_epoch(&conn).unwrap();
        assert!(!e1.is_empty());
        assert_eq!(e1, e2, "эпоха чеканится один раз");
    }

    #[test]
    fn fresh_host_has_fresh_epoch() {
        let a = db();
        let b = db();
        assert_ne!(host_epoch(&a).unwrap(), host_epoch(&b).unwrap(), "пересозданная лента — другая семья");
    }

    #[test]
    fn push_stores_and_pull_returns_in_order() {
        let conn = db();
        let entries = vec![change("dev-a", 1, "s1", 1), change("dev-a", 2, "s2", 1)];
        assert_eq!(push_entries(&conn, "dev-a", &entries).unwrap(), 2);

        let (all, max_seq, has_more) = pull_entries(&conn, 0, 100).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all[0].seq < all[1].seq, "порядок прибытия монотонен");
        assert_eq!(all[0].row_id, "s1");
        assert!(!has_more);
        assert_eq!(max_seq, all[1].seq);

        // since отсекает уже виденное
        let (rest, _, _) = pull_entries(&conn, all[0].seq, 100).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].row_id, "s2");

        // Страница limit=1: has_more и max_seq корректны для продолжения
        let (page1, max1, more1) = pull_entries(&conn, 0, 1).unwrap();
        assert_eq!(page1.len(), 1);
        assert!(more1, "за срезом есть ещё");
        assert_eq!(max1, page1[0].seq);
        let (page2, _, more2) = pull_entries(&conn, max1, 1).unwrap();
        assert_eq!(page2.len(), 1);
        assert!(!more2);
        assert_eq!(page2[0].row_id, "s2");

        // Пустая лента: max_seq не уходит назад
        let (none, max_empty, more_empty) = pull_entries(&conn, max_seq, 100).unwrap();
        assert!(none.is_empty());
        assert_eq!(max_empty, max_seq);
        assert!(!more_empty);
    }

    #[test]
    fn repush_same_entries_is_deduplicated() {
        let conn = db();
        let entries = vec![change("dev-a", 1, "s1", 1), change("dev-a", 2, "s2", 1)];
        assert_eq!(push_entries(&conn, "dev-a", &entries).unwrap(), 2);
        // Повторная посылка после падения посередине: ack есть, дублей нет.
        assert_eq!(push_entries(&conn, "dev-a", &entries).unwrap(), 0);
        let (all, _, _) = pull_entries(&conn, 0, 100).unwrap();
        assert_eq!(all.len(), 2, "хранится один раз");
    }

    #[test]
    fn same_client_seq_different_devices_kept() {
        let conn = db();
        // Одинаковый client_seq у разных устройств — норма: счётчики независимы.
        assert_eq!(push_entries(&conn, "dev-a", &[change("dev-a", 1, "s1", 1)]).unwrap(), 1);
        assert_eq!(push_entries(&conn, "dev-b", &[change("dev-b", 1, "s9", 3)]).unwrap(), 1);
        let (all, _, _) = pull_entries(&conn, 0, 100).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn foreign_device_in_batch_rejected() {
        let conn = db();
        let entries = vec![change("dev-a", 1, "s1", 1), change("dev-b", 2, "s2", 1)];
        assert!(push_entries(&conn, "dev-a", &entries).is_err());
        let (all, _, _) = pull_entries(&conn, 0, 100).unwrap();
        assert!(all.is_empty(), "чужая подпись отклоняет пачку целиком");
    }

    #[test]
    fn stored_change_round_trips_to_change() {
        let conn = db();
        let orig = change("dev-a", 1, "s1", 2);
        push_entries(&conn, "dev-a", std::slice::from_ref(&orig)).unwrap();
        let (all, _, _) = pull_entries(&conn, 0, 100).unwrap();
        let back = all[0].to_change();
        assert_eq!(back.device_id, orig.device_id);
        assert_eq!(back.client_seq, orig.client_seq);
        assert_eq!(back.row_json, orig.row_json, "содержимое не искажено лентой");
    }
}
