//! Обмен журналами синхронизации: применение чужих изменений с LWW,
//! журнал перезаписей, сборка исходящей очереди. Без Tauri — этот же код
//! станет серверным. Решения зафиксированы в docs/cloud/22-T2.2-APPLY-PLAN.md.

pub mod apply;
pub mod rows;

pub use apply::{apply_change, ApplyOutcome, Change, Op};
pub use rows::{canonical, row_json, same_content, write_row};
