//! Реэкспорт классификации таблиц из tutor-core и тесты её полноты против
//! реальной схемы. Константы живут в tutor-core, потому что они понадобятся
//! крейту синхронизации без Tauri; тесты живут здесь, потому что им нужны
//! миграции приложения.

pub use tutor_core::sync_tables::{
    classify, SyncedTable, TableClass, LOCAL_TABLES, SYNCED_TABLES, SYSTEM_TABLES,
};

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use std::path::{Path, PathBuf};

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("tutor-sync-tables-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn migrated_db(dir: &Path) -> Connection {
        let conn = Connection::open(dir.join("tutor.db")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        crate::db::migrations::run(&conn).unwrap();
        conn
    }

    fn all_tables(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn classification_covers_every_table() {
        let dir = tmp();
        let conn = migrated_db(&dir);
        let names = all_tables(&conn);
        assert!(names.len() > 10, "schema should have many tables, got {names:?}");
        let unclassified: Vec<&String> = names
            .iter()
            .filter(|n| classify(n) == TableClass::Unclassified)
            .collect();
        assert!(unclassified.is_empty(), "unclassified tables: {unclassified:?}");
        let synced = names
            .iter()
            .filter(|n| classify(n) == TableClass::Synced)
            .count();
        assert_eq!(synced, SYNCED_TABLES.len(), "every SYNCED table should be present and classified");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_classified_table_exists() {
        let dir = tmp();
        let conn = migrated_db(&dir);
        let exists = |name: &str| {
            conn.query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [name],
                |_| Ok(()),
            )
            .is_ok()
        };
        for t in SYNCED_TABLES {
            assert!(exists(t.name), "SYNCED table missing from schema: {}", t.name);
        }
        for name in LOCAL_TABLES {
            assert!(exists(name), "LOCAL table missing from schema: {name}");
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn synced_pk_columns_exist() {
        let dir = tmp();
        let conn = migrated_db(&dir);
        for t in SYNCED_TABLES {
            let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)").unwrap();
            let cols: Vec<String> = stmt
                .query_map([t.name], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            assert!(!cols.is_empty(), "no such table: {}", t.name);
            for pk in t.pk {
                assert!(cols.iter().any(|c| c == pk), "{} misses pk column {pk}", t.name);
            }
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_overlap_and_no_duplicates() {
        for t in SYNCED_TABLES {
            assert!(!LOCAL_TABLES.contains(&t.name), "in both lists: {}", t.name);
            assert!(!SYSTEM_TABLES.contains(&t.name), "synced and system: {}", t.name);
        }
        for name in LOCAL_TABLES {
            assert!(!SYSTEM_TABLES.contains(name), "local and system: {name}");
        }
        let mut synced: Vec<&str> = SYNCED_TABLES.iter().map(|t| t.name).collect();
        synced.sort_unstable();
        synced.dedup();
        assert_eq!(synced.len(), SYNCED_TABLES.len(), "duplicate SYNCED entries");
        let mut local = LOCAL_TABLES.to_vec();
        local.sort_unstable();
        local.dedup();
        assert_eq!(local.len(), LOCAL_TABLES.len(), "duplicate LOCAL entries");
    }
}
