//! Domain types and pure logic shared by the desktop app and the sync host:
//! lesson occurrences, recurrence expansion and the wall-clock zone.

pub mod occurrences;
pub mod sync_tables;
pub mod zone;

pub use occurrences::{
    exception_rank, expand, expand_weekly_starts_local, parse_any_date, parse_rule, LessonRow, Occ,
    ParsedRule,
};
pub use sync_tables::{classify, SyncedTable, TableClass, LOCAL_TABLES, SYNCED_TABLES, SYSTEM_TABLES};
pub use zone::Zone;
