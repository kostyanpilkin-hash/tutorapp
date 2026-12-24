//! Обмен журналами синхронизации: применение чужих изменений с LWW,
//! журнал перезаписей, сборка исходящей очереди. Без Tauri — этот же код
//! станет серверным. Решения зафиксированы в docs/cloud/22-T2.2-APPLY-PLAN.md.

pub mod apply;
pub mod host;
pub mod queue;
pub mod rows;

pub use apply::{apply_change, ApplyOutcome, Change, Op};
pub use host::{create_schema as create_host_schema, host_epoch, pull_entries, push_entries, StoredChange};
pub use queue::{apply_batch, collect_outbox, mark_pushed, with_suppressed};
pub use rows::{canonical, normalized, row_json, same_content, write_row};
