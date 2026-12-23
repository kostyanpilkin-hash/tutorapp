//! Telegram bot client, texts and message building shared by the desktop
//! app and the sync host. No Tauri and no database anywhere in this crate:
//! data arrives as parameters, persistence is injected by the host.

pub mod homework_wizard;
pub mod payremind;
pub mod rich;
pub mod review_wizard;
pub mod api;
pub mod jobs;
pub mod messages;
pub mod texts;
