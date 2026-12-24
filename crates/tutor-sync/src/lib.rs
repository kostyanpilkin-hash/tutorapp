//! Обмен журналами синхронизации: применение чужих изменений с LWW,
//! журнал перезаписей, сборка исходящей очереди. Без Tauri — этот же код
//! станет серверным. Решения зафиксированы в docs/cloud/22-T2.2-APPLY-PLAN.md.

pub mod apply;
pub mod client;
pub mod host;
pub mod host_web;
pub mod queue;
pub mod restore;
pub mod rows;

pub use apply::{apply_change, ApplyOutcome, Change, Op};
pub use client::{next_delay, sync_once, SyncReport};
pub use host::{create_schema as create_host_schema, host_epoch, pull_entries, push_entries, StoredChange};
pub use host_web::{host_router, SharedHostDb};
pub use queue::{apply_batch, collect_outbox, enqueue_existing, mark_pushed, with_suppressed};
pub use restore::restore_loser;
pub use rows::{canonical, live_row_ids, normalized, row_json, same_content, write_row};
