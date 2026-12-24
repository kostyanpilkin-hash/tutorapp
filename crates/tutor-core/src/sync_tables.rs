//! Классификация таблиц базы для синхронизации: какие таблицы синхронизируются
//! между устройствами, какие остаются локальными, какие — системные таблицы
//! самой синхронизации. Источник истины для генерации триггеров (миграция),
//! для клиента и для будущего хоста — поэтому живёт в tutor-core, без Tauri.
//!
//! Правила, зафиксированные при классификации:
//! - синхронизируются пользовательские данные, которые обязаны сходиться на
//!   устройствах; служебное состояние устройства — никогда;
//! - `activity_log` осознанно локален: журнал действий остаётся на устройстве,
//!   где действие совершено, иначе журнал раздувается и зацикливается;
//! - ни одна таблица схемы не должна остаться вне классификации — это
//!   проверяет тест полноты в src-tauri.

/// Синхронизируемая таблица.
pub struct SyncedTable {
    pub name: &'static str,
    /// Колонки первичного ключа — одна или несколько (составной ключ).
    /// Порядок колонок значим: ключ строки сериализуется в этом порядке.
    pub pk: &'static [&'static str],
    /// true — удаление мягкое (`UPDATE ... SET deleted_at`), в журнал уходит
    /// upsert с tombstone; false — жёсткое DELETE, в журнал уходит op delete.
    pub soft_delete: bool,
}

/// Self-FK колонки синхронизируемых таблиц: (таблица, колонка родителя).
/// Применение ленты идёт строго по порядку записей, а SQLite проверяет
/// внешние ключи немедленно — значит, родитель обязан попасть в ленту
/// РАНЬШЕ ребёнка. Для строк, созданных после включения синхронизации,
/// это даёт сама очередь (ребёнка нельзя создать без родителя локально).
/// Но посев и сверка перечисляют строки в физическом порядке rowid, а за
/// годы жизни базы rowid переиспользуются: исключение серии может лежать
/// раньше родителя — такие таблицы перечисляются топологически.
pub const SELF_FK: &[(&str, &str)] = &[("lessons", "recurrence_parent_id")];

/// Доменные таблицы: синхронизируются, журналируются триггерами.
pub const SYNCED_TABLES: &[SyncedTable] = &[
    // Ученики никогда не удаляются физически (флаг archived) — но delete-триггер
    // всё равно ставится единообразно, он просто не срабатывает.
    SyncedTable { name: "students", pk: &["id"], soft_delete: false },
    // Занятия удаляются жёстко; дети серии снимаются self-FK каскадом.
    SyncedTable { name: "lessons", pk: &["id"], soft_delete: false },
    // Связка занятие-ученик: составной ключ, жёсткое удаление (явное и каскад).
    SyncedTable { name: "lesson_students", pk: &["lesson_id", "student_id"], soft_delete: false },
    // Напоминания о занятии: жёсткое удаление, нет updated_at — только версия.
    SyncedTable { name: "reminders", pk: &["id"], soft_delete: false },
    SyncedTable { name: "homework", pk: &["id"], soft_delete: true },
    SyncedTable { name: "lesson_reviews", pk: &["id"], soft_delete: true },
    // Системный шаблон сидируется с одинаковым id везде — конфликтов не даёт.
    SyncedTable { name: "payment_templates", pk: &["id"], soft_delete: true },
    // Снуз — решение пользователя «не напоминать до X», а не состояние устройства:
    // иначе второе устройство напомнит снова (решение владельца, план T2.0 Р1).
    SyncedTable {
        name: "reminder_snoozes",
        pk: &["lesson_id", "instance_start", "minutes_before"],
        soft_delete: false,
    },
    // Архив долгов: при архивации живые строки удаляются, архив — единственная
    // копия. Не синхронизировать = молча терять историю долгов на втором
    // устройстве. Восстановление из архива удаляет архивные строки — delete-
    // триггеры нужны тоже. Объявленного PK нет — ключ составной.
    SyncedTable { name: "lesson_archive", pk: &["id"], soft_delete: false },
    SyncedTable { name: "archived_lessons", pk: &["archive_id", "id"], soft_delete: false },
    SyncedTable {
        name: "archived_lesson_students",
        pk: &["archive_id", "lesson_id", "student_id"],
        soft_delete: false,
    },
    SyncedTable { name: "archived_reminders", pk: &["archive_id", "id"], soft_delete: false },
];

/// Служебные локальные таблицы: никогда не синхронизируются.
pub const LOCAL_TABLES: &[&str] = &[
    // Настройки устройства — явно по спецификации.
    "settings",
    // Журнал действий остаётся на устройстве, где действие совершено.
    "activity_log",
    // Legacy-аудит той же природы (перенесён в activity_log миграцией).
    "student_settings_log",
    // Привязка чатов бота — состояние установки: если синхронизировать, оба
    // устройства начнут дублировать сообщения бота.
    "telegram_chats",
    // Дедупликация отправленного ботом.
    "telegram_sent",
    "telegram_refs",
    // «Уже напомнили на этом устройстве»: защита от повторного срабатывания
    // после перезапуска; синхронизация не даёт гоночной надёжности, только шум.
    "fired_reminders",
];

/// Системные таблицы синхронизации (создаются миграциями, не классифицируются
/// как доменные/локальные). Перечислены заранее, чтобы тест полноты мог
/// исключать их осмысленно, а не по одному префиксу.
pub const SYSTEM_TABLES: &[&str] = &["_outbox", "_sync_meta", "_sync_control", "_overwrites",
    // Временная таблица сверки семьи: живёт только во время reconcile.
    "_sync_seen", "_tombstones"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableClass {
    Synced,
    Local,
    System,
    /// Внутренние таблицы SQLite (sqlite_sequence и т.п.).
    Internal,
    /// Не классифицирована — тест полноты обязан падать на такой.
    Unclassified,
}

pub fn classify(table_name: &str) -> TableClass {
    if table_name.starts_with("sqlite_") {
        return TableClass::Internal;
    }
    if SYSTEM_TABLES.contains(&table_name) {
        return TableClass::System;
    }
    if SYNCED_TABLES.iter().any(|t| t.name == table_name) {
        return TableClass::Synced;
    }
    if LOCAL_TABLES.contains(&table_name) {
        return TableClass::Local;
    }
    TableClass::Unclassified
}
