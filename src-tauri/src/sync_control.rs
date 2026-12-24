//! Подавление журнала синхронизации для служебных записей (T2.1, решение Д7):
//! разовые миграции данных, стартовые чистки и будущее применение чужих
//! изменений не должны попадать в исходящую очередь.
use rusqlite::Connection;

/// Выполняет f в транзакции с подавленным журналом синхронизации.
/// Откат (ошибка f или COMMIT) снимает и контрольную строку.
pub fn with_sync_suppressed<T>(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_writes_after_suppression_still_journal() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        with_sync_suppressed(&conn, |c| {
            c.execute(
                "INSERT INTO students (id, name, created_at, updated_at) VALUES ('s1', 'Иван', '1', '1')",
                [],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM _outbox WHERE table_name = 'students'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "под подавлением журнал пуст");
        // Контрольная строка не осталась — обычная правка снова пишет журнал.
        let ctl: i64 = conn.query_row("SELECT COUNT(*) FROM _sync_control", [], |r| r.get(0)).unwrap();
        assert_eq!(ctl, 0);
        conn.execute("UPDATE students SET name = 'Мария' WHERE id = 's1'", []).unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM _outbox WHERE table_name = 'students'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn failed_suppression_rolls_back_cleanly() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        let r: Result<(), String> = with_sync_suppressed(&conn, |c| {
            c.execute(
                "INSERT INTO students (id, name, created_at, updated_at) VALUES ('s1', 'Иван', '1', '1')",
                [],
            )
            .map_err(|e| e.to_string())?;
            Err("boom".to_string())
        });
        assert!(r.is_err());
        // Откат полный: ни строки студента, ни контрольной строки.
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM students", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        let ctl: i64 = conn.query_row("SELECT COUNT(*) FROM _sync_control", [], |r| r.get(0)).unwrap();
        assert_eq!(ctl, 0);
    }
}
