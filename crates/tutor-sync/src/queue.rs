//! Сборка исходящей очереди в изменения и пакетное применение чужих изменений.
use crate::apply::{apply_change, ApplyOutcome, Change, Op};
use crate::rows::row_json;
use rusqlite::Connection;

/// Подавление журнала в транзакции — единственная реализация в workspace;
/// `with_sync_suppressed` в приложении — тонкая обёртка над ним.
/// Откат (ошибка f или COMMIT) снимает и контрольную строку.
pub fn with_suppressed<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<T, String> {
    conn.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let result = (|| {
        conn.execute("INSERT INTO _sync_control (key, value) VALUES ('suppress', '1')", [])
            .map_err(|e| e.to_string())?;
        let v = f(conn)?;
        conn.execute("DELETE FROM _sync_control WHERE key = 'suppress'", [])
            .map_err(|e| e.to_string())?;
        Ok(v)
    })();
    match result {
        Ok(v) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            Ok(v)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// Прямая постановка живой строки в исходящую очередь её текущей версией —
/// не через триггеры, а явной записью. Нужна сверке семьи (reconcile): строки,
/// которых нет в новой ленте, должны вернуть себя в семью. Повторная постановка
/// безвредна: сборка очереди сплавляет дубли.
pub fn enqueue_existing(conn: &Connection, table: &str, row_id: &str) -> Result<(), String> {
    let row = crate::rows::row_json(conn, table, row_id).map_err(|e| e.to_string())?;
    let Some(row) = row else {
        return Ok(()); // строка удалилась, пока сверкали, — нечего досылать
    };
    let version = row["version"].as_i64().unwrap_or(1);
    conn.execute(
        "INSERT INTO _outbox (table_name, row_id, op, version, created_at)
         VALUES (?1, ?2, 'upsert', ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
        rusqlite::params![table, row_id, version],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

struct RawEntry {
    seq: i64,
    table_name: String,
    row_id: String,
    op: String,
    version: i64,
}

/// Собирает исходящую очередь в изменения для отправки.
///
/// Записи одной строки сплавляются в одно изменение: version — последняя,
/// base_version — первая версия в очереди минус один (то, что писатель видел
/// до своих правок). Порядок изменений — по ПЕРВОМУ появлению строки: так
/// родители никогда не оказываются после детей (FK на принимающей стороне),
/// а содержимое всё равно последнее. Срез по limit идёт по сырым записям —
/// продолжение очереди естественно достраивает базу следующей пачки.
pub fn collect_outbox(conn: &Connection, device_id: &str, limit: i64) -> Result<Vec<Change>, String> {
    let mut st = conn
        .prepare("SELECT seq, table_name, row_id, op, version FROM _outbox ORDER BY seq LIMIT ?1")
        .map_err(|e| e.to_string())?;
    let raw: Vec<RawEntry> = st
        .query_map([limit], |r| {
            Ok(RawEntry {
                seq: r.get(0)?,
                table_name: r.get(1)?,
                row_id: r.get(2)?,
                op: r.get(3)?,
                version: r.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e: rusqlite::Error| e.to_string())?;

    // Группировка по (table,row) с сохранением порядка первого появления.
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: std::collections::HashMap<(String, String), Vec<&RawEntry>> = std::collections::HashMap::new();
    for e in &raw {
        let key = (e.table_name.clone(), e.row_id.clone());
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(e);
    }

    let mut out = Vec::new();
    for key in order {
        let entries = &groups[&key];
        let first = entries[0];
        let last = entries[entries.len() - 1];
        let op = if last.op == "delete" { Op::Delete } else { Op::Upsert };
        let row = match op {
            Op::Upsert => row_json(conn, &last.table_name, &last.row_id).map_err(|e| e.to_string())?,
            Op::Delete => None,
        };
        out.push(Change {
            device_id: device_id.to_string(),
            client_seq: last.seq,
            table_name: last.table_name.clone(),
            row_id: last.row_id.clone(),
            op,
            version: last.version,
            base_version: first.version - 1,
            row_json: row,
        });
    }
    Ok(out)
}

/// Помечает записи очереди доставленными: удаляет всё до указанного seq
/// включительно. Повторная посылка при падении между ack и чисткой
/// проглатывается хостом благодаря UNIQUE(device_id, client_seq).
pub fn mark_pushed(conn: &Connection, up_to_client_seq: i64) -> Result<(), String> {
    conn.execute("DELETE FROM _outbox WHERE seq <= ?1", [up_to_client_seq])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Применяет пачку чужих изменений в одной транзакции с подавленным журналом —
/// иначе чужие правки породили бы записи в нашей исходящей очереди, и обмен
/// ушёл бы в эхо-петлю. Записи собственного устройства пропускаются всегда:
/// применять своё эхо бессмысленно, а после чужой победы оно родило бы
/// ложную перезапись.
pub fn apply_batch(conn: &Connection, own_device_id: &str, changes: &[Change]) -> Result<Vec<ApplyOutcome>, String> {
    with_suppressed(conn, |c| {
        let mut out = Vec::new();
        for ch in changes {
            if ch.device_id == own_device_id {
                continue;
            }
            // Без контекста sqlite-ошибка вроде «FOREIGN KEY constraint failed»
            // не говорит, на какой строке ленты всё встало, — а именно эта
            // запись и нужна для разбора.
            out.push(apply_change(c, ch).map_err(|e| {
                format!("{} {} v{}: {e}", ch.table_name, ch.row_id.replace('\u{1f}', "|"), ch.version)
            })?);
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Toy-схема повторяет боевую механику: таблица, журнал, контрольная
    /// таблица и чувствительные к подавлению триггеры.
    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE t (id TEXT PRIMARY KEY, name TEXT, version INTEGER NOT NULL DEFAULT 1);
             CREATE TABLE _outbox (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, table_name TEXT NOT NULL,
                row_id TEXT NOT NULL, op TEXT NOT NULL, version INTEGER NOT NULL, created_at TEXT NOT NULL);
             CREATE TABLE _sync_control (key TEXT PRIMARY KEY, value TEXT NOT NULL);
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
             END;",
        )
        .unwrap();
        c
    }

    fn insert_outbox(c: &Connection, row_id: &str, op: &str, version: i64) {
        c.execute(
            "INSERT INTO _outbox (table_name, row_id, op, version, created_at) VALUES ('t', ?1, ?2, ?3, 'now')",
            rusqlite::params![row_id, op, version],
        )
        .unwrap();
    }

    #[test]
    fn enqueue_existing_uses_current_version() {
        let c = conn();
        c.execute_batch(
            "INSERT INTO _sync_control VALUES ('suppress', '1');
             INSERT INTO t (id, name, version) VALUES ('a', 'живой', 4);
             DELETE FROM _sync_control;",
        )
        .unwrap();
        enqueue_existing(&c, "t", "a").unwrap();
        let changes = collect_outbox(&c, "dev", 100).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].version, 4, "уезжает текущая версия строки");
        assert!(matches!(changes[0].op, Op::Upsert));
        // Отсутствующая строка — не ошибка, просто нечего досылать.
        enqueue_existing(&c, "t", "нет-такой").unwrap();
    }

    #[test]
    fn collect_coalesces_row() {
        let c = conn();
        // Строка на версии 5; в очереди её правки 3, 4, 5. Сама вставка строки —
        // под подавлением, иначе триггер добавит лишнюю запись в очередь теста.
        c.execute_batch(
            "INSERT INTO _sync_control VALUES ('suppress', '1');
             INSERT INTO t (id, name, version) VALUES ('a', 'последнее', 5);
             DELETE FROM _sync_control;",
        )
        .unwrap();
        for v in [3, 4, 5] {
            insert_outbox(&c, "a", "upsert", v);
        }
        let changes = collect_outbox(&c, "dev", 1000).unwrap();
        assert_eq!(changes.len(), 1, "три записи одной строки сплавлены в одно изменение");
        let ch = &changes[0];
        assert_eq!(ch.version, 5);
        assert_eq!(ch.base_version, 2, "база — первая версия очереди минус один");
        assert_eq!(ch.row_json.as_ref().unwrap()["name"], json!("последнее"));
    }

    #[test]
    fn collect_delete_after_edits() {
        let c = conn();
        insert_outbox(&c, "a", "upsert", 3);
        insert_outbox(&c, "a", "upsert", 4);
        insert_outbox(&c, "a", "delete", 5);
        let changes = collect_outbox(&c, "dev", 1000).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].op, Op::Delete);
        assert_eq!(changes[0].version, 5);
        assert_eq!(changes[0].base_version, 2, "база — от первой записи, даже для delete");
        assert!(changes[0].row_json.is_none());
    }

    #[test]
    fn insert_delete_before_first_sync() {
        let c = conn();
        insert_outbox(&c, "a", "upsert", 1);
        insert_outbox(&c, "a", "delete", 2);
        let changes = collect_outbox(&c, "dev", 1000).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].op, Op::Delete);
        assert_eq!(changes[0].base_version, 0, "строка умерла, не успев родиться для мира");
    }

    #[test]
    fn collect_reads_consistent_content() {
        let c = conn();
        c.execute_batch(
            "INSERT INTO _sync_control VALUES ('suppress', '1');
             INSERT INTO t (id, name, version) VALUES ('a', 'старое', 2);
             DELETE FROM _sync_control;",
        )
        .unwrap();
        insert_outbox(&c, "a", "upsert", 2);
        // Правка ПОСЛЕ записи в очередь — но до collect. Содержимое читается
        // в момент сбора и соответствует последней версии очереди.
        c.execute_batch(
            "INSERT INTO _sync_control VALUES ('suppress', '1');
             UPDATE t SET name = 'новое', version = 3 WHERE id = 'a';
             DELETE FROM _sync_control;",
        )
        .unwrap();
        insert_outbox(&c, "a", "upsert", 3);
        let changes = collect_outbox(&c, "dev", 1000).unwrap();
        assert_eq!(changes[0].row_json.as_ref().unwrap()["name"], json!("новое"));
        assert_eq!(changes[0].version, 3);
    }

    #[test]
    fn mark_pushed_deletes() {
        let c = conn();
        insert_outbox(&c, "a", "upsert", 1);
        insert_outbox(&c, "b", "upsert", 1);
        insert_outbox(&c, "c", "upsert", 1);
        let changes = collect_outbox(&c, "dev", 1000).unwrap();
        let watermark = changes[1].client_seq;
        mark_pushed(&c, watermark).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "осталась только запись после водораздела");
        let rest = collect_outbox(&c, "dev", 1000).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].row_id, "c");
    }

    #[test]
    fn apply_batch_suppresses_journal() {
        let c = conn();
        let incoming = vec![Change {
            device_id: "dev-b".into(),
            client_seq: 7,
            table_name: "t".into(),
            row_id: "x".into(),
            op: Op::Upsert,
            version: 2,
            base_version: 0,
            row_json: Some(json!({"id": "x", "name": "чужое", "version": 2})),
        }];
        let outcomes = apply_batch(&c, "dev-a", &incoming).unwrap();
        assert_eq!(outcomes, vec![ApplyOutcome::Applied]);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM _outbox", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "применение чужого не порождает эхо в исходящей очереди");
        // А строка появилась — именно с входящей версией.
        let v: i64 = c.query_row("SELECT version FROM t WHERE id = 'x'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
    }
}
