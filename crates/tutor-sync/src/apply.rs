//! Применение чужого изменения к локальной базе: last-writer-wins с
//! детерминированными ничьими и журналом перезаписей. Правила (Р5 плана):
//! 1. версия больше — победила;
//! 2. равные версии и одинаковое содержимое — идемпотентный пропуск;
//! 3. равные версии, delete против upsert — побеждает delete;
//! 4. равные версии, два разных upsert — побеждает лексикографически
//!    больший каноничный JSON (правило произвольное, но одинаковое на всех
//!    устройствах — иначе базы не сойдутся).
use crate::rows::{canonical, delete_row, row_json, same_content, write_row};
use rusqlite::Connection;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Upsert,
    Delete,
}

/// Одно изменение из чужой исходящей очереди.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Change {
    pub device_id: String,
    pub client_seq: i64,
    pub table_name: String,
    pub row_id: String,
    pub op: Op,
    pub version: i64,
    /// Версия строки, которую видел писатель до первой из сплавленных правок.
    pub base_version: i64,
    /// Полное содержимое строки при upsert; None при delete.
    pub row_json: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Изменение применено (чисто или победив в конфликте).
    Applied,
    /// Такое же содержимое уже есть — повторная посылка, не конфликт.
    Idempotent,
    /// Локальная версия новее/сильнее — входящее отклонено.
    Rejected,
    /// Входящее проиграло надгробию — строка остаётся удалённой.
    Tombstoned,
}

fn tombstone_version(conn: &Connection, table: &str, row_id: &str) -> Result<Option<i64>, rusqlite::Error> {
    conn.query_row(
        "SELECT version FROM _tombstones WHERE table_name = ?1 AND row_id = ?2",
        rusqlite::params![table, row_id],
        |r| r.get(0),
    )
    .map(Some)
    .or_else(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        other => Err(other),
    })
}

fn write_tombstone(conn: &Connection, table: &str, row_id: &str, version: i64) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO _tombstones (table_name, row_id, version, deleted_at)
         VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![table, row_id, version],
    )?;
    Ok(())
}

fn journal_overwrite(conn: &Connection, ch: &Change, loser: &Value, winner: &Value) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO _overwrites (id, table_name, row_id, loser_json, winner_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![
            uuid::Uuid::new_v4().to_string(),
            ch.table_name,
            ch.row_id,
            canonical(loser),
            canonical(winner)
        ],
    )?;
    Ok(())
}

/// Снимок стороны конфликта для журнала: строка как есть или метка удаления.
fn deletion_snapshot(version: i64) -> Value {
    json!({"op": "delete", "version": version})
}

/// Применённое чужое изменение поглощает всё, что отложено в нашей очереди
/// по этой строке: записи безнадёжно устарели — их содержимое либо проиграло
/// (и уже видно в перезаписях), либо поглощено входящей версией. Оставленные,
/// они увезли бы обречённые номера версий с чужим содержимым.
fn drop_pending(conn: &Connection, ch: &Change) -> Result<(), rusqlite::Error> {
    conn.execute(
        "DELETE FROM _outbox WHERE table_name = ?1 AND row_id = ?2",
        rusqlite::params![ch.table_name, ch.row_id],
    )?;
    Ok(())
}

/// Применяет одно изменение. Транзакция и подавление журнала — снаружи
/// (см. apply_batch): здесь только решение и запись.
pub fn apply_change(conn: &Connection, ch: &Change) -> Result<ApplyOutcome, rusqlite::Error> {
    let local_row = row_json(conn, &ch.table_name, &ch.row_id)?;
    let tomb = tombstone_version(conn, &ch.table_name, &ch.row_id)?;
    let row_ver = local_row.as_ref().and_then(|r| r["version"].as_i64()).unwrap_or(0);
    // Строка и её надгробие не сосуществуют (ins-триггер снимает), но для
    // надёжности сравниваем с новейшим из двух.
    let local_ver = row_ver.max(tomb.unwrap_or(0));
    let local_deleted = local_row.is_none() && tomb.is_some();

    // Снимок входящей стороны единообразно: upsert — содержимое, delete — метка.
    let incoming_snapshot = match ch.op {
        Op::Upsert => ch.row_json.clone().unwrap_or_else(|| json!({})),
        Op::Delete => deletion_snapshot(ch.version),
    };

    // 1. Идемпотентность: то же содержимое той же версии — повтор, не конфликт.
    if ch.op == Op::Upsert && row_ver == ch.version {
        if let (Some(local), Some(incoming)) = (local_row.as_ref(), ch.row_json.as_ref()) {
            if same_content(local, incoming) {
                return Ok(ApplyOutcome::Idempotent);
            }
        }
    }
    if ch.op == Op::Delete && local_deleted && tomb.unwrap_or(0) >= ch.version {
        return Ok(ApplyOutcome::Idempotent);
    }

    // Применить входящее как есть: upsert — записать строку входящей версии
    // и снять надгробие; delete — удалить и оставить надгробие входящей версии.
    let apply_incoming = |conn: &Connection| -> Result<(), rusqlite::Error> {
        match ch.op {
            Op::Upsert => {
                if let Some(row) = ch.row_json.as_ref() {
                    write_row(conn, &ch.table_name, row)?;
                }
                conn.execute(
                    "DELETE FROM _tombstones WHERE table_name = ?1 AND row_id = ?2",
                    rusqlite::params![ch.table_name, ch.row_id],
                )?;
            }
            Op::Delete => {
                delete_row(conn, &ch.table_name, &ch.row_id)?;
                write_tombstone(conn, &ch.table_name, &ch.row_id, ch.version)?;
            }
        }
        Ok(())
    };

    // 2. Чистое ускорение: локальная версия ровно та, что видел писатель, —
    // мы не расходились, применяем без конфликта.
    if local_ver == ch.base_version {
        apply_incoming(conn)?;
        drop_pending(conn, ch)?;
        return Ok(ApplyOutcome::Applied);
    }

    // 3. Конфликт: обе стороны двигали строку. Победитель по правилам Р5.
    let incoming_is_delete = ch.op == Op::Delete;
    let incoming_wins = if ch.version != local_ver {
        ch.version > local_ver
    } else if incoming_is_delete != local_deleted {
        incoming_is_delete
    } else {
        // Ничья одного типа: лексикографически большее каноничное содержимое
        // в нормализации — иначе null-колонки, которыми обрастает записанная
        // строка, решали бы ничью вместо самого содержимого.
        let local_snapshot = local_row.clone().unwrap_or_else(|| deletion_snapshot(local_ver));
        canonical(&crate::rows::normalized(&incoming_snapshot)) > canonical(&crate::rows::normalized(&local_snapshot))
    };

    let local_snapshot = match local_row.as_ref() {
        Some(r) => r.clone(),
        None if local_deleted => deletion_snapshot(local_ver),
        None => Value::Null,
    };

    if incoming_wins {
        if local_snapshot != Value::Null {
            journal_overwrite(conn, ch, &local_snapshot, &incoming_snapshot)?;
        }
        apply_incoming(conn)?;
        drop_pending(conn, ch)?;
        Ok(ApplyOutcome::Applied)
    } else {
        journal_overwrite(conn, ch, &incoming_snapshot, &local_snapshot)?;
        Ok(if local_deleted {
            ApplyOutcome::Tombstoned
        } else {
            ApplyOutcome::Rejected
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE t (id TEXT PRIMARY KEY, name TEXT, amount REAL, version INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE _tombstones (
                table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                version INTEGER NOT NULL, deleted_at TEXT NOT NULL,
                PRIMARY KEY (table_name, row_id));
             CREATE TABLE _overwrites (
                id TEXT PRIMARY KEY, table_name TEXT NOT NULL, row_id TEXT NOT NULL,
                loser_json TEXT NOT NULL, winner_json TEXT NOT NULL,
                created_at TEXT NOT NULL, seen INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE _outbox (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, table_name TEXT NOT NULL,
                row_id TEXT NOT NULL, op TEXT NOT NULL, version INTEGER NOT NULL, created_at TEXT NOT NULL);",
        )
        .unwrap();
        c
    }

    fn change(row_id: &str, op: Op, version: i64, base: i64, row: Option<Value>) -> Change {
        Change {
            device_id: "dev-a".into(),
            client_seq: 1,
            table_name: "t".into(),
            row_id: row_id.into(),
            op,
            version,
            base_version: base,
            row_json: row,
        }
    }

    fn local_row(conn: &Connection, id: &str, name: &str, version: i64) {
        conn.execute(
            "INSERT INTO t (id, name, version) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, name, version],
        )
        .unwrap();
    }

    fn overwrites(conn: &Connection) -> Vec<(String, String)> {
        let mut st = conn.prepare("SELECT loser_json, winner_json FROM _overwrites").unwrap();
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    fn upsert_row(id: &str, name: &str, version: i64) -> Value {
        json!({"id": id, "name": name, "version": version})
    }

    #[test]
    fn row_json_roundtrip() {
        let c = conn();
        write_row(&c, "t", &json!({"id": "a", "name": "Иван", "amount": 12.5, "version": 3})).unwrap();
        let row = row_json(&c, "t", "a").unwrap().unwrap();
        assert_eq!(row["name"], json!("Иван"));
        assert_eq!(row["amount"], json!(12.5));
        assert_eq!(row["version"], json!(3));
        // update-путь: то же id с новым содержимым перезаписывает, не дублирует
        write_row(&c, "t", &json!({"id": "a", "name": "Мария", "amount": null, "version": 4})).unwrap();
        let row = row_json(&c, "t", "a").unwrap().unwrap();
        assert_eq!(row["name"], json!("Мария"));
        assert_eq!(row["amount"], Value::Null);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn apply_clean_fastforward() {
        let c = conn();
        let ch = change("a", Op::Upsert, 3, 0, Some(upsert_row("a", "Иван", 3)));
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Applied);
        let row = row_json(&c, "t", "a").unwrap().unwrap();
        assert_eq!(row["version"], json!(3), "версия путешествует со строкой");
    }

    #[test]
    fn apply_idempotent_same() {
        let c = conn();
        let ch = change("a", Op::Upsert, 3, 0, Some(upsert_row("a", "Иван", 3)));
        apply_change(&c, &ch).unwrap();
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Idempotent);
        assert!(overwrites(&c).is_empty(), "повтор — не конфликт");
    }

    #[test]
    fn apply_lww_newer_wins() {
        let c = conn();
        local_row(&c, "a", "локальная", 2);
        let ch = change("a", Op::Upsert, 4, 0, Some(upsert_row("a", "входящая", 4)));
        // base 0 ≠ local 2 — расходимся, но входящая новее
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Applied);
        let row = row_json(&c, "t", "a").unwrap().unwrap();
        assert_eq!(row["name"], json!("входящая"));
        assert_eq!(row["version"], json!(4));
        let ow = overwrites(&c);
        assert_eq!(ow.len(), 1, "локальная проигравшая в журнале");
        assert!(ow[0].0.contains("локальная"), "loser — локальная строка");
        assert!(ow[0].1.contains("входящая"), "winner — входящая");
    }

    #[test]
    fn apply_lww_older_rejected() {
        let c = conn();
        local_row(&c, "a", "локальная", 5);
        let ch = change("a", Op::Upsert, 3, 0, Some(upsert_row("a", "входящая", 3)));
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Rejected);
        let row = row_json(&c, "t", "a").unwrap().unwrap();
        assert_eq!(row["name"], json!("локальная"), "строка не тронута");
        let ow = overwrites(&c);
        assert_eq!(ow.len(), 1);
        assert!(ow[0].0.contains("входящая"), "loser — входящая");
        assert!(ow[0].1.contains("локальная"), "winner — локальная");
    }

    #[test]
    fn apply_tie_delete_wins() {
        let c = conn();
        local_row(&c, "a", "локальная", 3);
        let ch = change("a", Op::Delete, 3, 0, None);
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Applied);
        assert!(row_json(&c, "t", "a").unwrap().is_none(), "строка удалена");
        let v: i64 = c
            .query_row("SELECT version FROM _tombstones WHERE table_name = 't' AND row_id = 'a'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 3);
        assert_eq!(overwrites(&c).len(), 1, "удалённая правка видна");
    }

    #[test]
    fn apply_tie_lexicographic() {
        // Оба v3, разное содержимое — победитель детерминирован в обе стороны.
        let outcome = |local_name: &str, incoming_name: &str| {
            let c = conn();
            local_row(&c, "a", local_name, 3);
            let ch = change("a", Op::Upsert, 3, 0, Some(upsert_row("a", incoming_name, 3)));
            apply_change(&c, &ch).unwrap();
            row_json(&c, "t", "a").unwrap().unwrap()["name"].as_str().unwrap().to_string()
        };
        let ab = outcome("ааа", "ббб");
        let ba = outcome("ббб", "ааа");
        assert_eq!(ab, ba, "победитель не зависит от того, кто локальный");
    }

    #[test]
    fn apply_zombie_rejected() {
        let c = conn();
        write_tombstone(&c, "t", "a", 5).unwrap();
        let ch = change("a", Op::Upsert, 4, 0, Some(upsert_row("a", "зомби", 4)));
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Tombstoned);
        assert!(row_json(&c, "t", "a").unwrap().is_none(), "строка не воскресла");
        assert_eq!(overwrites(&c).len(), 1);
    }

    #[test]
    fn apply_newer_than_tombstone_inserts() {
        let c = conn();
        write_tombstone(&c, "t", "a", 3).unwrap();
        let ch = change("a", Op::Upsert, 6, 0, Some(upsert_row("a", "воскрешённая законно", 6)));
        assert_eq!(apply_change(&c, &ch).unwrap(), ApplyOutcome::Applied);
        assert!(row_json(&c, "t", "a").unwrap().is_some());
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM _tombstones WHERE table_name = 't' AND row_id = 'a'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "надгробие снято перерождением");
    }

    #[test]
    fn apply_delete_writes_tombstone_version() {
        let c = conn();
        local_row(&c, "a", "локальная", 2);
        let ch = change("a", Op::Delete, 5, 0, None);
        apply_change(&c, &ch).unwrap();
        let v: i64 = c
            .query_row("SELECT version FROM _tombstones WHERE table_name = 't' AND row_id = 'a'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 5, "надгробие несёт версию входящего удаления, не локальную+1");
    }
}
