//! Database schema and migrations of the app, shared by the desktop shell
//! and the sync infrastructure. Moved out of src-tauri verbatim: the same
//! `run(conn)` builds or upgrades any database — a fresh install, a
//! years-old user file, or a server-side materialization of the sync feed.
//! Idempotent by design: safe to call on every open.

use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

const STUDENT_COLORS: &[&str] = &[
    "#3b82f6", "#22c55e", "#f59e0b", "#ef4444", "#8b5cf6", "#ec4899", "#14b8a6",
];

pub fn run(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS lessons (
            id TEXT PRIMARY KEY,
            student_name TEXT NOT NULL,
            subject TEXT NOT NULL DEFAULT '',
            start_at TEXT NOT NULL,
            duration_minutes INTEGER NOT NULL DEFAULT 60,
            cost REAL,
            currency TEXT,
            link TEXT,
            notes TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'scheduled',
            payment_status TEXT NOT NULL DEFAULT 'unpaid',
            recurrence_rule TEXT,
            recurrence_parent_id TEXT,
            recurrence_instance_date TEXT,
            color TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            FOREIGN KEY (recurrence_parent_id) REFERENCES lessons(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS reminders (
            id TEXT PRIMARY KEY,
            lesson_id TEXT NOT NULL,
            minutes_before INTEGER NOT NULL,
            FOREIGN KEY (lesson_id) REFERENCES lessons(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS reminder_snoozes (
            lesson_id TEXT NOT NULL,
            instance_start TEXT NOT NULL,
            minutes_before INTEGER NOT NULL,
            snooze_until TEXT NOT NULL,
            PRIMARY KEY (lesson_id, instance_start, minutes_before)
        );

        CREATE TABLE IF NOT EXISTS fired_reminders (
            lesson_id TEXT NOT NULL,
            instance_start TEXT NOT NULL,
            minutes_before INTEGER NOT NULL,
            fired_at TEXT,
            PRIMARY KEY (lesson_id, instance_start, minutes_before)
        );

        CREATE TABLE IF NOT EXISTS students (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            phone TEXT,
            email TEXT,
            messenger TEXT,
            parents TEXT,
            birth_date TEXT,
            notes TEXT NOT NULL DEFAULT '',
            timezone TEXT,
            default_cost REAL,
            default_currency TEXT,
            default_link TEXT,
            default_duration INTEGER,
            color TEXT,
            photo_path TEXT,
            paid_lessons INTEGER NOT NULL DEFAULT 0,
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS lesson_students (
            lesson_id TEXT NOT NULL,
            student_id TEXT NOT NULL,
            cost REAL,
            currency TEXT,
            payment_status TEXT NOT NULL DEFAULT 'unpaid',
            PRIMARY KEY (lesson_id, student_id),
            FOREIGN KEY (lesson_id) REFERENCES lessons(id) ON DELETE CASCADE,
            FOREIGN KEY (student_id) REFERENCES students(id)
        );

        CREATE TABLE IF NOT EXISTS homework (
            id TEXT PRIMARY KEY,
            student_id TEXT NOT NULL REFERENCES students(id),
            text TEXT NOT NULL,
            assigned_at TEXT NOT NULL,
            due_at TEXT,
            status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','closed')),
            result TEXT CHECK (result IN ('not_done','partial','with_errors','done')),
            checked_at TEXT,
            lesson_key TEXT,
            delivered_at TEXT,
            done_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_homework_student ON homework(student_id, deleted_at);

        INSERT OR IGNORE INTO settings (key, value) VALUES ('language', 'ru');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('theme', 'light');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('timezone', 'Europe/Moscow');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('default_duration', '60');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('default_reminders', '[1440,15,0]');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('default_calendar_view', 'week');
        INSERT OR IGNORE INTO settings (key, value) VALUES ('v3_migrated', '0');
        ",
    )
    .map_err(|e| e.to_string())?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS lesson_reviews (
            id TEXT PRIMARY KEY,
            lesson_id TEXT NOT NULL,
            lesson_date TEXT NOT NULL,
            student_id TEXT NOT NULL REFERENCES students(id),
            mood TEXT CHECK (mood IN ('fire','great','good','ok','tired','hard','down','storm')),
            phrase TEXT,
            text TEXT,
            visible_to_student INTEGER NOT NULL DEFAULT 1,
            visibility TEXT NOT NULL DEFAULT 'all' CHECK (visibility IN ('private','student','parent','all')),
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_lesson_reviews_student ON lesson_reviews(student_id, deleted_at);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_lesson_reviews_live_triple ON lesson_reviews(lesson_id, lesson_date, student_id) WHERE deleted_at IS NULL;
        CREATE TABLE IF NOT EXISTS payment_templates (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            text TEXT NOT NULL,
            is_default INTEGER NOT NULL DEFAULT 0,
            is_system INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT
        );
        INSERT OR IGNORE INTO payment_templates (id, name, text, is_default, is_system, created_at, updated_at)
          VALUES ('system-default', 'Стандартный', 'Здравствуйте, {имя}! Напоминаю про оплату занятий. Неоплачено занятий: {занятия}, сумма: {сумма}. Заранее спасибо!', 1, 1, '2024-01-01T00:00:00Z', '2024-01-01T00:00:00Z');
        ",
    )
    .map_err(|e| e.to_string())?;

    let _ = conn.execute(
        "ALTER TABLE lessons ADD COLUMN payment_status TEXT NOT NULL DEFAULT 'unpaid'",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE lessons ADD COLUMN materials TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE lessons ADD COLUMN materials_link TEXT",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE fired_reminders ADD COLUMN fired_at TEXT",
        [],
    );

    let _ = conn.execute(
        "ALTER TABLE students ADD COLUMN lesson_note TEXT NOT NULL DEFAULT ''",
        [],
    );

    let _ = conn.execute(
        "ALTER TABLE students ADD COLUMN paid_lessons INTEGER NOT NULL DEFAULT 0",
        [],
    );

    let _ = conn.execute(
        "ALTER TABLE lesson_students ADD COLUMN debt_archived INTEGER NOT NULL DEFAULT 0",
        [],
    );

    let _ = conn.execute(
        "ALTER TABLE lesson_students ADD COLUMN paid_via_prepaid INTEGER NOT NULL DEFAULT 0",
        [],
    );

    let _ = conn.execute(
        "ALTER TABLE lessons ADD COLUMN started_at TEXT",
        [],
    );

    migrate_reminder_snoozes(conn)?;

    migrate_v3_students(conn)?;
    migrate_v4_parent_fields(conn)?;
    ensure_indexes(conn)?;

    let _ = conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES ('default_calendar_view', 'week')",
        [],
    );
    let _ = conn.execute(
        "INSERT OR IGNORE INTO settings (key, value) VALUES ('onboarding_done', '0')",
        [],
    );

    // Add student settings log table for currency/cost change tracking
    let _ = conn.execute(
        "CREATE TABLE IF NOT EXISTS student_settings_log (
            id TEXT PRIMARY KEY,
            student_id TEXT NOT NULL,
            field TEXT NOT NULL,
            old_value TEXT,
            new_value TEXT,
            changed_at TEXT NOT NULL,
            FOREIGN KEY (student_id) REFERENCES students(id) ON DELETE CASCADE
        )",
        [],
    );

    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_student_settings_log_student_id ON student_settings_log(student_id)",
        [],
    );

    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_student_settings_log_changed_at ON student_settings_log(changed_at)",
        [],
    );

    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS lesson_archive (
            id TEXT PRIMARY KEY,
            action TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS archived_lessons (
            archive_id TEXT NOT NULL,
            id TEXT, student_name TEXT, subject TEXT, start_at TEXT, duration_minutes INTEGER,
            cost REAL, currency TEXT, link TEXT, notes TEXT, status TEXT, payment_status TEXT,
            recurrence_rule TEXT, recurrence_parent_id TEXT, recurrence_instance_date TEXT,
            color TEXT, created_at TEXT, updated_at TEXT, materials TEXT, materials_link TEXT
        );
        CREATE TABLE IF NOT EXISTS archived_lesson_students (
            archive_id TEXT NOT NULL,
            lesson_id TEXT, student_id TEXT, cost REAL, currency TEXT, payment_status TEXT
        );
        CREATE TABLE IF NOT EXISTS archived_reminders (
            archive_id TEXT NOT NULL,
            id TEXT, lesson_id TEXT, minutes_before INTEGER
        );",
    );

    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity_log (
            id TEXT PRIMARY KEY,
            category TEXT NOT NULL,
            action TEXT NOT NULL,
            entity_id TEXT,
            entity_name TEXT,
            field TEXT,
            old_value TEXT,
            new_value TEXT,
            details TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_activity_log_created ON activity_log(created_at);",
    );

    migrate_activity_log(conn)?;

    // Telegram bot: linked chats (owner now; students later) and sent-message
    // dedupe keys (reminders, digests).
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS telegram_chats (
            chat_id INTEGER PRIMARY KEY,
            role TEXT NOT NULL DEFAULT 'owner',
            student_id TEXT,
            title TEXT,
            linked_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS telegram_sent (
            key TEXT PRIMARY KEY,
            sent_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS telegram_refs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            lesson_key TEXT NOT NULL,
            created_at TEXT NOT NULL
        );",
    );
    let _ = conn.execute(
        "DELETE FROM telegram_sent WHERE sent_at < datetime('now', '-14 days')",
        [],
    );
    let _ = conn.execute(
        "DELETE FROM telegram_refs WHERE created_at < datetime('now', '-30 days')",
        [],
    );

    // Indexes for common lookups.
    let _ = conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_lessons_start ON lessons(start_at);
         CREATE INDEX IF NOT EXISTS idx_lessons_parent ON lessons(recurrence_parent_id);
         CREATE INDEX IF NOT EXISTS idx_lesson_students_lesson ON lesson_students(lesson_id);
         CREATE INDEX IF NOT EXISTS idx_lesson_students_student ON lesson_students(student_id);
         CREATE INDEX IF NOT EXISTS idx_reminders_lesson ON reminders(lesson_id);",
    );

    // Retention: keep the newest 5000 journal entries.
    let _ = conn.execute(
        "DELETE FROM activity_log WHERE id IN (
            SELECT id FROM activity_log ORDER BY created_at DESC LIMIT -1 OFFSET 5000
        )",
        [],
    );

    // Последней — миграция синхронизации: миграции данных выше остаются
    // нежурналированными естественно (триггеров ещё не было).
    migrate_v5_reviews(conn)?;

    migrate_sync(conn)?;

    Ok(())
}

fn migrate_activity_log(conn: &Connection) -> Result<(), String> {
    let migrated: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'activity_log_migrated'",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "0".to_string());
    if migrated == "1" {
        return Ok(());
    }
    let _ = conn.execute(
        "INSERT INTO activity_log (id, category, action, entity_id, entity_name, field, old_value, new_value, details, created_at)
         SELECT l.id, 'student', 'settings_changed', l.student_id, s.name, l.field, l.old_value, l.new_value, NULL, l.changed_at
         FROM student_settings_log l LEFT JOIN students s ON s.id = l.student_id",
        [],
    );
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('activity_log_migrated', '1')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_indexes(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE INDEX IF NOT EXISTS idx_lessons_start_at ON lessons(start_at);
        CREATE INDEX IF NOT EXISTS idx_lessons_recurrence_parent ON lessons(recurrence_parent_id);
        CREATE INDEX IF NOT EXISTS idx_lesson_students_student ON lesson_students(student_id);
        CREATE INDEX IF NOT EXISTS idx_reminders_lesson ON reminders(lesson_id);
        CREATE INDEX IF NOT EXISTS idx_lesson_students_lesson_payment ON lesson_students(lesson_id, payment_status);
        CREATE INDEX IF NOT EXISTS idx_lessons_status ON lessons(status);
        CREATE INDEX IF NOT EXISTS idx_lessons_payment_status ON lessons(payment_status);
        ",
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn migrate_reminder_snoozes(conn: &Connection) -> Result<(), String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'reminder_snooze'",
            [],
            |r| r.get(0),
        )
        .ok();

    if let Some(raw) = raw {
        let map: std::collections::HashMap<String, String> =
            serde_json::from_str(&raw).unwrap_or_default();
        for (key, snooze_until) in map {
            let parts: Vec<&str> = key.split('|').collect();
            if parts.len() != 3 {
                continue;
            }
            let Ok(minutes_before) = parts[2].parse::<i64>() else {
                continue;
            };
            conn.execute(
                "INSERT OR IGNORE INTO reminder_snoozes (lesson_id, instance_start, minutes_before, snooze_until)
                 VALUES (?1, ?2, ?3, ?4)",
                params![parts[0], parts[1], minutes_before, snooze_until],
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute("DELETE FROM settings WHERE key = 'reminder_snooze'", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[allow(clippy::type_complexity)]
fn migrate_v3_students(conn: &Connection) -> Result<(), String> {
    let migrated: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'v3_migrated'",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "0".to_string());

    if migrated == "1" {
        return Ok(());
    }

    let mut stmt = conn
        .prepare("SELECT DISTINCT student_name FROM lessons WHERE student_name != ''")
        .map_err(|e| e.to_string())?;

    let names: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let now = Utc::now().to_rfc3339();
    for (i, name) in names.iter().enumerate() {
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM students WHERE name = ?1",
                params![name],
                |r| r.get::<_, i64>(0),
            )
            .map(|c| c > 0)
            .unwrap_or(false);

        if exists {
            continue;
        }

        let id = Uuid::new_v4().to_string();
        let color = STUDENT_COLORS[i % STUDENT_COLORS.len()];
        conn.execute(
            "INSERT INTO students (id, name, notes, color, archived, created_at, updated_at)
             VALUES (?1, ?2, '', ?3, 0, ?4, ?4)",
            params![id, name, color, now],
        )
        .map_err(|e| e.to_string())?;
    }

    let mut lesson_stmt = conn
        .prepare("SELECT id, student_name, cost, currency, payment_status FROM lessons")
        .map_err(|e| e.to_string())?;

    let lessons: Vec<(String, String, Option<f64>, Option<String>, String)> = lesson_stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    for (lesson_id, student_name, cost, currency, payment_status) in lessons {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM lesson_students WHERE lesson_id = ?1",
                params![lesson_id],
                |r| r.get(0),
            )
            .unwrap_or(0);

        if count > 0 {
            continue;
        }

        if let Ok(student_id) = conn.query_row(
            "SELECT id FROM students WHERE name = ?1 LIMIT 1",
            params![student_name],
            |r| r.get::<_, String>(0),
        ) {
            conn.execute(
                "INSERT OR IGNORE INTO lesson_students (lesson_id, student_id, cost, currency, payment_status)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![lesson_id, student_id, cost, currency, payment_status],
            )
            .map_err(|e| e.to_string())?;

            if let Ok(Some(c)) = conn.query_row(
                "SELECT color FROM students WHERE id = ?1",
                params![student_id],
                |r| r.get::<_, Option<String>>(0),
            ) {
                let _ = conn.execute(
                    "UPDATE lessons SET color = ?2 WHERE id = ?1 AND (color IS NULL OR color = '')",
                    params![lesson_id, c],
                );
            }
        }
    }

    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('v3_migrated', '1')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

fn parse_legacy_parents(raw: &str) -> (Option<String>, Option<String>, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None, None);
    }

    let mut messenger: Option<String> = None;
    let mut phone: Option<String> = None;
    let mut name = trimmed.to_string();

    if let Some(at) = trimmed.find('@') {
        let handle: String = trimmed[at..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '@' || *c == '_' || *c == '.')
            .collect();
        if handle.len() > 1 {
            messenger = Some(handle.clone());
            name = name.replace(&handle, "");
        }
    }

    for token in trimmed.split_whitespace() {
        let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 7 {
            let normalized = if token.starts_with('+') {
                format!("+{}", digits)
            } else {
                digits
            };
            phone = Some(normalized);
            name = name.replace(token, "");
        }
    }

    if messenger.is_none() {
        let lower = trimmed.to_lowercase();
        for prefix in ["t.me/", "telegram:", "wa.me/", "viber:"] {
            if let Some(idx) = lower.find(prefix) {
                let slice = &trimmed[idx..];
                let handle = slice.split_whitespace().next().unwrap_or("").to_string();
                if !handle.is_empty() {
                    messenger = Some(handle.clone());
                    name = name.replace(&handle, "");
                }
                break;
            }
        }
    }

    let name = name
        .replace(['(', ')', ',', ';', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();

    (
        if name.is_empty() { None } else { Some(name) },
        phone,
        messenger,
    )
}

fn migrate_v4_parent_fields(conn: &Connection) -> Result<(), String> {
    let _ = conn.execute(
        "ALTER TABLE students ADD COLUMN payment_reminder_mode TEXT NOT NULL DEFAULT 'manual' CHECK (payment_reminder_mode IN ('off','manual','after_lesson','weekly','monthly'))",
        [],
    );
    let _ = conn.execute("ALTER TABLE students ADD COLUMN reminder_after_hours INTEGER NOT NULL DEFAULT 24", []);
    let _ = conn.execute("ALTER TABLE students ADD COLUMN reminder_weekday INTEGER", []);
    let _ = conn.execute("ALTER TABLE students ADD COLUMN reminder_month_day INTEGER", []);
    let _ = conn.execute("ALTER TABLE students ADD COLUMN parent_name TEXT", []);
    let _ = conn.execute("ALTER TABLE students ADD COLUMN parent_phone TEXT", []);
    let _ = conn.execute("ALTER TABLE students ADD COLUMN parent_messenger TEXT", []);

    let migrated: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'v4_parent_fields_migrated'",
            [],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "0".to_string());

    if migrated == "1" {
        return Ok(());
    }

    let mut stmt = conn
        .prepare("SELECT id, parents, parent_name FROM students WHERE parents IS NOT NULL AND parents != ''")
        .map_err(|e| e.to_string())?;

    let rows: Vec<(String, String, Option<String>)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    for (id, parents, existing_name) in rows {
        if existing_name.is_some() {
            continue;
        }
        let (name, phone, messenger) = parse_legacy_parents(&parents);
        conn.execute(
            "UPDATE students SET parent_name = ?2, parent_phone = ?3, parent_messenger = ?4 WHERE id = ?1",
            params![id, name, phone, messenger],
        )
        .map_err(|e| e.to_string())?;
    }

    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('v4_parent_fields_migrated', '1')",
        [],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

// --- T2.1: версии строк и журнал исходящих изменений -------------------------
//
// Механика зафиксирована решениями эксперимента (docs/cloud/20): ins-триггер
// не содержит вложенных UPDATE (кросс-триггеры срабатывают даже при
// recursive_triggers=OFF), инкремент версии живёт только в upd-триггере,
// подавление — контрольная строка в _sync_control в рамках транзакции.

/// Ключ строки: pk-значения в порядке колонок, склеенные char(31) — см. Д6.
fn key_expr(t: &tutor_core::sync_tables::SyncedTable, prefix: Option<&str>) -> String {
    t.pk.iter()
        .map(|c| match prefix {
            Some(p) => format!("COALESCE({p}.{c},'')"),
            None => format!("COALESCE({c},'')"),
        })
        .collect::<Vec<_>>()
        .join(" || char(31) || ")
}

/// NULL-безопасное равенство pk для вложенного bump (схема архивных NULL допускает).
fn pk_where(t: &tutor_core::sync_tables::SyncedTable) -> String {
    t.pk.iter()
        .map(|c| format!("{c} IS NEW.{c}"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn trigger_sql(t: &tutor_core::sync_tables::SyncedTable) -> String {
    let name = t.name;
    let key_new = key_expr(t, Some("NEW"));
    let key_old = key_expr(t, Some("OLD"));
    let pkwhere = pk_where(t);
    // Подавление — in-body условие (не WHEN): надгробие удаления пишется ВСЕГДА,
    // даже под подавлением журнала — удаление оставляет след навсегда, иначе
    // чужая запоздалая правка воскресит строку зомби. Форма INSERT…SELECT…WHERE
    // доказана экспериментом (docs/cloud/20, сценарий 6b).
    let suppress = "NOT EXISTS (SELECT 1 FROM _sync_control WHERE key='suppress' AND value='1')";
    let now = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";
    format!(
        "DROP TRIGGER IF EXISTS trg_{name}_ins;
         CREATE TRIGGER trg_{name}_ins AFTER INSERT ON {name}
         BEGIN
           INSERT INTO _outbox (table_name, row_id, op, version, created_at)
           SELECT '{name}', {key_new}, 'upsert', NEW.version, {now}
           WHERE {suppress};
           DELETE FROM _tombstones WHERE table_name = '{name}' AND row_id = {key_new};
         END;
         DROP TRIGGER IF EXISTS trg_{name}_upd;
         CREATE TRIGGER trg_{name}_upd AFTER UPDATE ON {name}
         BEGIN
           UPDATE {name} SET version = version + 1 WHERE {pkwhere} AND {suppress};
           INSERT INTO _outbox (table_name, row_id, op, version, created_at)
           SELECT '{name}', {key_new}, 'upsert', NEW.version + 1, {now}
           WHERE {suppress};
         END;
         DROP TRIGGER IF EXISTS trg_{name}_del;
         CREATE TRIGGER trg_{name}_del AFTER DELETE ON {name}
         BEGIN
           INSERT INTO _outbox (table_name, row_id, op, version, created_at)
           SELECT '{name}', {key_old}, 'delete', OLD.version + 1, {now}
           WHERE {suppress};
           INSERT OR REPLACE INTO _tombstones (table_name, row_id, version, deleted_at)
           VALUES ('{name}', {key_old}, OLD.version + 1, {now});
         END;"
    )
}

/// Одноразовый посев очереди для строк, существовавших до миграции (Р4):
/// первый обмен увозит полное состояние. Под флагом outbox_seeded — повтор
/// ничего не добавляет.
fn seed_outbox_if_needed(conn: &Connection) -> Result<(), String> {
    let seeded = conn
        .query_row("SELECT value FROM _sync_meta WHERE key = 'outbox_seeded'", [], |r| r.get::<_, String>(0))
        .is_ok();
    if seeded {
        return Ok(());
    }
    for t in tutor_core::sync_tables::SYNCED_TABLES {
        if tutor_core::sync_tables::SELF_FK.iter().any(|(name, _)| *name == t.name) {
            // Таблица с self-FK: родители обязаны предшествовать детям (см.
            // SELF_FK в tutor-core) — перечисляем топологически, построчно.
            for (id, version) in
                tutor_sync::rows::rows_in_feed_order(conn, t.name).map_err(|e| e.to_string())?
            {
                conn.execute(
                    "INSERT INTO _outbox (table_name, row_id, op, version, created_at)
                     VALUES (?1, ?2, 'upsert', ?3, strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
                    rusqlite::params![t.name, id, version],
                )
                .map_err(|e| e.to_string())?;
            }
            continue;
        }
        conn.execute(
            &format!(
                "INSERT INTO _outbox (table_name, row_id, op, version, created_at)
                 SELECT '{}', {}, 'upsert', version, strftime('%Y-%m-%dT%H:%M:%fZ','now') FROM {}",
                t.name,
                key_expr(t, None),
                t.name
            ),
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    conn.execute("INSERT INTO _sync_meta (key, value) VALUES ('outbox_seeded', '1')", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// v5: пересоздание lesson_reviews — новый CHECK настроений (8 значений)
/// и колонка visibility 4-х состояний. Таблица synced: версии и pk
/// сохраняются, триггеры пересоздаются следующим шагом migrate_sync.
/// Идемпотентно: работает только когда колонки visibility ещё нет.
fn migrate_v5_reviews(conn: &Connection) -> Result<(), String> {
    let has_col: bool = conn
        .prepare("PRAGMA table_info(lesson_reviews)")
        .map_err(|e| e.to_string())?
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .any(|name| name == "visibility");
    if has_col {
        return Ok(());
    }
    // До эпохи sync version могла ещё не существовать — добиваем её в
    // старую таблицу, чтобы SELECT ниже её видел (ошибка «есть уже» ловится).
    let _ = conn.execute(
        "ALTER TABLE lesson_reviews ADD COLUMN version INTEGER NOT NULL DEFAULT 1",
        [],
    );
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE lesson_reviews_v5 (
            id TEXT PRIMARY KEY,
            lesson_id TEXT NOT NULL,
            lesson_date TEXT NOT NULL,
            student_id TEXT NOT NULL REFERENCES students(id),
            mood TEXT CHECK (mood IN ('fire','great','good','ok','tired','hard','down','storm')),
            phrase TEXT,
            text TEXT,
            visible_to_student INTEGER NOT NULL DEFAULT 1,
            visibility TEXT NOT NULL DEFAULT 'all' CHECK (visibility IN ('private','student','parent','all')),
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT,
            version INTEGER NOT NULL DEFAULT 1
        );
        INSERT INTO lesson_reviews_v5
          SELECT id, lesson_id, lesson_date, student_id, mood, phrase, text,
                 visible_to_student,
                 CASE WHEN visible_to_student = 1 THEN 'all' ELSE 'private' END,
                 created_at, updated_at, deleted_at, version
          FROM lesson_reviews;
        DROP TABLE lesson_reviews;
        ALTER TABLE lesson_reviews_v5 RENAME TO lesson_reviews;
        CREATE INDEX IF NOT EXISTS idx_lesson_reviews_student ON lesson_reviews(student_id, deleted_at);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_lesson_reviews_live_triple ON lesson_reviews(lesson_id, lesson_date, student_id) WHERE deleted_at IS NULL;",
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

fn migrate_sync(conn: &Connection) -> Result<(), String> {
    use tutor_core::sync_tables::SYNCED_TABLES;
    for t in SYNCED_TABLES {
        // Повторный запуск: ошибка «column already exists» игнорируется — стиль проекта.
        let _ = conn.execute(
            &format!("ALTER TABLE {} ADD COLUMN version INTEGER NOT NULL DEFAULT 1", t.name),
            [],
        );
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _outbox (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            table_name TEXT NOT NULL,
            row_id TEXT NOT NULL,
            op TEXT NOT NULL CHECK (op IN ('upsert','delete')),
            version INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_outbox_row ON _outbox(table_name, row_id);
        CREATE TABLE IF NOT EXISTS _sync_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS _sync_control (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS _tombstones (
            table_name TEXT NOT NULL,
            row_id TEXT NOT NULL,
            version INTEGER NOT NULL,
            deleted_at TEXT NOT NULL,
            PRIMARY KEY (table_name, row_id)
        );
        CREATE TABLE IF NOT EXISTS _overwrites (
            id TEXT PRIMARY KEY,
            table_name TEXT NOT NULL,
            row_id TEXT NOT NULL,
            loser_json TEXT NOT NULL,
            winner_json TEXT NOT NULL,
            created_at TEXT NOT NULL,
            seen INTEGER NOT NULL DEFAULT 0
        );",
    )
    .map_err(|e| e.to_string())?;
    // Идентификатор устройства чеканится один раз — им подписываются исходящие
    // изменения, хост различает по нему писателей.
    conn.execute(
        "INSERT OR IGNORE INTO _sync_meta (key, value) VALUES ('device_id', ?1)",
        [uuid::Uuid::new_v4().to_string()],
    )
    .map_err(|e| e.to_string())?;
    // Триггеры пересоздаются при каждом старте: апгрейд приложения подхватывает
    // исправления формы без отдельных миграций.
    for t in SYNCED_TABLES {
        conn.execute_batch(&trigger_sql(t)).map_err(|e| e.to_string())?;
    }
    seed_outbox_if_needed(conn)?;
    Ok(())
}


#[cfg(test)]
mod sync_tests {
    use super::*;

    fn migrated() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        run(&conn).unwrap();
        conn
    }

    /// table_name, row_id, op, version — в порядке очереди.
    fn outbox(conn: &Connection) -> Vec<(String, String, String, i64)> {
        let mut stmt = conn
            .prepare("SELECT table_name, row_id, op, version FROM _outbox ORDER BY seq")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    /// Журнал только по одной таблице: посев захватывает системный шаблон
    /// payment_templates, поэтому считать надо построчно по своей таблице.
    fn outbox_for(conn: &Connection, table: &str) -> Vec<(String, String, String, i64)> {
        outbox(conn).into_iter().filter(|r| r.0 == table).collect()
    }

    fn insert_student(conn: &Connection, id: &str) {
        conn.execute(
            "INSERT INTO students (id, name, created_at, updated_at) VALUES (?1, 'Иван', '1', '1')",
            [id],
        )
        .unwrap();
    }

    fn insert_lesson(conn: &Connection, id: &str, parent: Option<&str>) {
        conn.execute(
            "INSERT INTO lessons (id, student_name, start_at, recurrence_parent_id, created_at, updated_at)
             VALUES (?1, 'Иван', '2026-12-24T10:00:00Z', ?2, '1', '1')",
            params![id, parent],
        )
        .unwrap();
    }

    #[test]
    fn triggers_exist_for_every_synced_table() {
        let conn = migrated();
        for t in tutor_core::sync_tables::SYNCED_TABLES {
            for suffix in ["ins", "upd", "del"] {
                let name = format!("trg_{}_{}", t.name, suffix);
                let exists = conn
                    .query_row(
                        "SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1",
                        [&name],
                        |_| Ok(()),
                    )
                    .is_ok();
                assert!(exists, "missing trigger {name}");
            }
        }
    }

    #[test]
    fn insert_writes_one_outbox_row() {
        let conn = migrated();
        insert_student(&conn, "s1");
        let rows = outbox_for(&conn, "students");
        assert_eq!(rows.len(), 1, "ровно одна запись, не две — страховка кросс-триггерной ловушки");
        assert_eq!(rows[0], ("students".into(), "s1".into(), "upsert".into(), 1));
    }

    #[test]
    fn update_bumps_version() {
        let conn = migrated();
        insert_student(&conn, "s1");
        conn.execute("UPDATE students SET name = 'Пётр' WHERE id = 's1'", []).unwrap();
        let v: i64 = conn.query_row("SELECT version FROM students WHERE id = 's1'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
        conn.execute("UPDATE students SET name = 'Мария' WHERE id = 's1'", []).unwrap();
        let v: i64 = conn.query_row("SELECT version FROM students WHERE id = 's1'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 3);
        let rows = outbox_for(&conn, "students");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].3, 2);
        assert_eq!(rows[2].3, 3);
        assert!(rows.iter().all(|r| r.2 == "upsert"));
    }

    #[test]
    fn soft_delete_is_upsert() {
        let conn = migrated();
        insert_student(&conn, "s1");
        conn.execute(
            "INSERT INTO homework (id, student_id, text, assigned_at, created_at, updated_at)
             VALUES ('h1', 's1', 'параграф 5', '1', '1', '1')",
            [],
        )
        .unwrap();
        conn.execute("UPDATE homework SET deleted_at = '2', updated_at = '2' WHERE id = 'h1'", []).unwrap();
        let rows = outbox(&conn);
        let hw: Vec<_> = rows.iter().filter(|r| r.0 == "homework").collect();
        assert_eq!(hw.len(), 2);
        assert_eq!(hw[1].2, "upsert", "мягкое удаление — это UPDATE, в журнале upsert");
        assert_eq!(hw[1].3, 2);
    }

    #[test]
    fn hard_delete_writes_delete() {
        let conn = migrated();
        insert_lesson(&conn, "l1", None);
        conn.execute("DELETE FROM lessons WHERE id = 'l1'", []).unwrap();
        let rows = outbox(&conn);
        let del: Vec<_> = rows.iter().filter(|r| r.2 == "delete").collect();
        assert_eq!(del.len(), 1);
        assert_eq!(del[0].0, "lessons");
        assert_eq!(del[0].1, "l1");
        assert_eq!(del[0].3, 2, "удаление новее последней версии строки (1+1)");
    }

    #[test]
    fn cascade_children_each_journaled() {
        let conn = migrated();
        insert_student(&conn, "s1");
        insert_lesson(&conn, "parent", None);
        insert_lesson(&conn, "child1", Some("parent"));
        insert_lesson(&conn, "child2", Some("parent"));
        for lid in ["parent", "child1", "child2"] {
            conn.execute(
                "INSERT INTO lesson_students (lesson_id, student_id) VALUES (?1, 's1')",
                [lid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO reminders (id, lesson_id, minutes_before) VALUES (?1, ?2, 15)",
                params![format!("r-{lid}"), lid],
            )
            .unwrap();
        }
        let before = outbox(&conn).len();
        // Чистый каскад: удаляем только родителя, детей снимает FK.
        conn.execute("DELETE FROM lessons WHERE id = 'parent'", []).unwrap();
        let rows = outbox(&conn);
        let new = &rows[before..];
        let del_ids: Vec<_> = new.iter().filter(|r| r.2 == "delete").map(|r| (r.0.clone(), r.1.clone())).collect();
        for expected in [
            ("lessons".to_string(), "parent".to_string()),
            ("lessons".to_string(), "child1".to_string()),
            ("lessons".to_string(), "child2".to_string()),
        ] {
            assert!(del_ids.contains(&expected), "нет delete для {expected:?}");
        }
        for lid in ["parent", "child1", "child2"] {
            let key = format!("{lid}\u{1f}s1");
            assert!(
                del_ids.contains(&("lesson_students".to_string(), key.clone())),
                "нет delete для lesson_students {key}"
            );
            assert!(
                del_ids.iter().any(|(t, k)| t == "reminders" && k == &format!("r-{lid}")),
                "нет delete для reminders r-{lid}"
            );
        }
    }

    #[test]
    fn composite_key_format() {
        let conn = migrated();
        insert_student(&conn, "s1");
        insert_lesson(&conn, "l1", None);
        conn.execute("INSERT INTO lesson_students (lesson_id, student_id) VALUES ('l1', 's1')", []).unwrap();
        let rows = outbox(&conn);
        let ls = rows.iter().find(|r| r.0 == "lesson_students").expect("запись lesson_students");
        assert_eq!(ls.1, "l1\u{1f}s1", "ключ склеен unit separator в порядке pk-колонок");
    }

    #[test]
    fn upsert_conflict_single_entry() {
        let conn = migrated();
        insert_lesson(&conn, "l1", None);
        let upsert = "INSERT INTO reminder_snoozes (lesson_id, instance_start, minutes_before, snooze_until)
                      VALUES ('l1', '2026-12-24T10:00:00Z', 15, '1')
                      ON CONFLICT(lesson_id, instance_start, minutes_before)
                      DO UPDATE SET snooze_until = excluded.snooze_until";
        conn.execute(upsert, []).unwrap();
        conn.execute(upsert, []).unwrap();
        let rows = outbox(&conn);
        let sz: Vec<_> = rows.iter().filter(|r| r.0 == "reminder_snoozes").collect();
        assert_eq!(sz.len(), 2, "вставка + конфликтная правка = по одной записи на каждую");
        assert_eq!(sz[0].3, 1);
        assert_eq!(sz[1].3, 2);
        assert_eq!(sz[1].2, "upsert");
    }

    #[test]
    fn suppression_blocks_journal() {
        let conn = migrated();
        conn.execute_batch(
            "BEGIN;
             INSERT INTO _sync_control (key, value) VALUES ('suppress', '1');
             INSERT INTO students (id, name, created_at, updated_at) VALUES ('s1', 'Иван', '1', '1');
             UPDATE students SET name = 'Пётр' WHERE id = 's1';
             DELETE FROM _sync_control WHERE key = 'suppress';
             COMMIT;",
        )
        .unwrap();
        assert_eq!(outbox_for(&conn, "students").len(), 0, "под подавлением журнал пуст");
        conn.execute("UPDATE students SET name = 'Мария' WHERE id = 's1'", []).unwrap();
        assert_eq!(outbox_for(&conn, "students").len(), 1, "после снятия подавления журнал пишется");
        // Подавленная правка не инкрементировала версию — она осталась 1 до первой честной правки.
        let v: i64 = conn.query_row("SELECT version FROM students WHERE id = 's1'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2, "первая неподавленная правка: 1+1");
    }

    #[test]
    fn insert_select_journals_each_row() {
        let conn = migrated();
        conn.execute_batch(
            "INSERT INTO students (id, name, created_at, updated_at)
             SELECT 'a', 'А', '1', '1' UNION ALL SELECT 'b', 'Б', '1', '1' UNION ALL SELECT 'c', 'В', '1', '1';",
        )
        .unwrap();
        let rows = outbox_for(&conn, "students");
        assert_eq!(rows.len(), 3, "INSERT … SELECT журналируется построчно");
    }

    #[test]
    fn migration_is_idempotent() {
        let conn = migrated();
        insert_student(&conn, "s1");
        let rows_before = outbox(&conn).len();
        let triggers_before: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'", [], |r| r.get(0))
            .unwrap();
        run(&conn).unwrap();
        assert_eq!(outbox(&conn).len(), rows_before, "повторный прогон ничего не дублирует в журнале");
        let triggers_after: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(triggers_before, triggers_after);
    }

    #[test]
    fn seeding_covers_preexisting_rows() {
        let conn = migrated();
        // Строки «до миграции»: вставлены под подавлением, в журнал не попали.
        conn.execute_batch(
            "BEGIN;
             INSERT INTO _sync_control (key, value) VALUES ('suppress', '1');
             INSERT INTO students (id, name, created_at, updated_at) VALUES ('old1', 'Иван', '1', '1');
             INSERT INTO students (id, name, created_at, updated_at) VALUES ('old2', 'Мария', '1', '1');
             DELETE FROM _sync_control WHERE key = 'suppress';
             COMMIT;",
        )
        .unwrap();
        assert_eq!(outbox_for(&conn, "students").len(), 0);
        // Сбрасываем флаг и зовём посев повторно — как миграция на базе с данными.
        conn.execute("DELETE FROM _sync_meta WHERE key = 'outbox_seeded'", []).unwrap();
        seed_outbox_if_needed(&conn).unwrap();
        let rows = outbox_for(&conn, "students");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.2 == "upsert" && r.3 == 1));
        assert!(rows.iter().any(|r| r.1 == "old1"));
        assert!(rows.iter().any(|r| r.1 == "old2"));
        // Повторный посев ничего не добавляет.
        let total = outbox(&conn).len();
        seed_outbox_if_needed(&conn).unwrap();
        assert_eq!(outbox(&conn).len(), total);
    }

    #[test]
    fn seeding_orders_lesson_parents_before_children() {
        let conn = migrated();
        // Реальная база за годы жизни переиспользует rowid: исключение серии
        // может лежать в таблице РАНЬШЕ родителя. Воспроизводим это честно:
        // ребёнок вставлен первым (FK временно выключен — иначе не вставить).
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             BEGIN;
             INSERT INTO _sync_control (key, value) VALUES ('suppress', '1');
             INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, recurrence_parent_id, recurrence_instance_date, created_at, updated_at)
             VALUES ('child', 'Иван', '', '2026-01-10T10:00:00Z', 60, 'parent', '2026-01-10', '1', '1');
             INSERT INTO lessons (id, student_name, subject, start_at, duration_minutes, recurrence_rule, created_at, updated_at)
             VALUES ('parent', 'Иван', '', '2026-01-03T10:00:00Z', 60, 'weekly', '1', '1');
             DELETE FROM _sync_control WHERE key = 'suppress';
             COMMIT;
             PRAGMA foreign_keys = ON;",
        )
        .unwrap();
        // Контроль фикстуры: ребёнок физически раньше родителя.
        let child_rowid: i64 = conn.query_row("SELECT rowid FROM lessons WHERE id = 'child'", [], |r| r.get(0)).unwrap();
        let parent_rowid: i64 = conn.query_row("SELECT rowid FROM lessons WHERE id = 'parent'", [], |r| r.get(0)).unwrap();
        assert!(child_rowid < parent_rowid, "фикстура обязана иметь инвертированный порядок rowid");
        conn.execute("DELETE FROM _sync_meta WHERE key = 'outbox_seeded'", []).unwrap();
        seed_outbox_if_needed(&conn).unwrap();
        let rows = outbox_for(&conn, "lessons");
        let pos = |id: &str| rows.iter().position(|r| r.1 == id).unwrap();
        assert!(
            pos("parent") < pos("child"),
            "родитель серии обязан попасть в очередь раньше исключения — иначе применение на другом устройстве упадёт по FK"
        );
    }

    #[test]
    fn delete_writes_tombstone_even_suppressed() {
        let conn = migrated();
        conn.execute_batch(
            "BEGIN;
             INSERT INTO _sync_control (key, value) VALUES ('suppress', '1');
             INSERT INTO students (id, name, created_at, updated_at) VALUES ('s1', 'Иван', '1', '1');
             DELETE FROM students WHERE id = 's1';
             DELETE FROM _sync_control WHERE key = 'suppress';
             COMMIT;",
        )
        .unwrap();
        assert_eq!(outbox_for(&conn, "students").len(), 0, "журнал подавлен");
        // Но надгробие осталось: удаление — действие, а действия безследно не исчезают.
        let v: i64 = conn
            .query_row(
                "SELECT version FROM _tombstones WHERE table_name = 'students' AND row_id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 2, "надгробие новее последней версии строки (1+1)");
    }

    #[test]
    fn insert_drops_tombstone() {
        let conn = migrated();
        insert_student(&conn, "s1");
        conn.execute("DELETE FROM students WHERE id = 's1'", []).unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM _tombstones WHERE table_name = 'students' AND row_id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "надгробие появилось");
        insert_student(&conn, "s1");
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM _tombstones WHERE table_name = 'students' AND row_id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 0, "перерождение строки снимает надгробие");
    }

    #[test]
    fn tombstone_version_tracks_edits() {
        let conn = migrated();
        insert_student(&conn, "s1");
        conn.execute("UPDATE students SET name = 'Пётр' WHERE id = 's1'", []).unwrap();
        conn.execute("UPDATE students SET name = 'Мария' WHERE id = 's1'", []).unwrap();
        let v: i64 = conn.query_row("SELECT version FROM students WHERE id = 's1'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 3);
        conn.execute("DELETE FROM students WHERE id = 's1'", []).unwrap();
        let v: i64 = conn
            .query_row(
                "SELECT version FROM _tombstones WHERE table_name = 'students' AND row_id = 's1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v, 4, "надгробие — следующая версия линии правок");
    }

    #[test]
    fn device_id_minted_once() {
        let conn = migrated();
        let id: String = conn
            .query_row("SELECT value FROM _sync_meta WHERE key = 'device_id'", [], |r| r.get(0))
            .unwrap();
        assert!(id.len() >= 32, "device_id чеканится при миграции");
        run(&conn).unwrap();
        let id2: String = conn
            .query_row("SELECT value FROM _sync_meta WHERE key = 'device_id'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(id, id2, "повторный прогон не перечеканивает устройство");
    }

    #[test]
    fn insert_with_explicit_version_journals_same_version() {
        let conn = migrated();
        // Восстановление проигравшей рождает строку заново с версией новее
        // надгробия — журнал обязан увезти ИМЕННО её, а не жёсткую единицу.
        conn.execute(
            "INSERT INTO students (id, name, version, created_at, updated_at) VALUES ('s1', 'Иван', 7, '1', '1')",
            [],
        )
        .unwrap();
        let v: i64 = conn
            .query_row("SELECT version FROM _outbox WHERE table_name = 'students' AND row_id = 's1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 7, "версия в журнале — версия рождения строки");
        // Обычная вставка без явной версии — по-прежнему журналируется единицей.
        conn.execute(
            "INSERT INTO students (id, name, created_at, updated_at) VALUES ('s2', 'Пётр', '1', '1')",
            [],
        )
        .unwrap();
        let v: i64 = conn
            .query_row("SELECT version FROM _outbox WHERE table_name = 'students' AND row_id = 's2'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn overwrites_table_exists() {
        let conn = migrated();
        conn.execute(
            "INSERT INTO _overwrites (id, table_name, row_id, loser_json, winner_json, created_at)
             VALUES ('o1', 'students', 's1', '{}', '{}', '1')",
            [],
        )
        .unwrap();
        let seen: i64 = conn
            .query_row("SELECT seen FROM _overwrites WHERE id = 'o1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(seen, 0, "новая перезапись не просмотрена");
    }
}
