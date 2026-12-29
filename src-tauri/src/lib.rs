mod commands;
mod db;
mod domain;
mod http_server;
mod models;
mod occurrences;
mod recurrence;
mod scheduler;
mod sync_client;
mod sync_control;
#[cfg(test)]
mod sync_integration_tests;
pub mod sync_tables;
mod telegram;
mod testharness;
#[cfg(windows)]
mod windows_toast;

use commands::{
    finance::*, homework::*, lessons::*, reminders::*, settings::*, shortcut::*, students::*,
    students_bulk::*, window_fx::*,
};
use db::{init_db, AppState};
use scheduler::start_scheduler;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager, WindowEvent,
};
use tauri_plugin_notification::NotificationExt;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = init_db().expect("Failed to initialize database");

    let mut builder = tauri::Builder::default();
    // Sandbox instances (TUTOR_APP_DATA_DIR set) must start freely next to the main app.
    if std::env::var_os("TUTOR_APP_DATA_DIR").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // If user launches the app again, focus the already opened window.
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![]),
        ))
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_lessons,
            get_expanded_lessons,
            get_lesson,
            create_lesson,
            update_lesson,
            split_lesson_series,
            delete_lesson,
            delete_lesson_series,
            delete_lesson_series_from_instance,
            restore_lesson_archive,
            update_lesson_status,
            start_lesson,
            check_overlaps,
            get_today_lessons,
            get_fired_reminders,
            get_settings,
            set_setting,
            app_info,
            get_db_path,
            backup_database,
            snooze_reminder,
            create_desktop_shortcut,
            get_finance_report,
            get_debt_lessons,
            mark_debt_paid,
            set_debt_archived,
            get_students,
            get_student,
            create_student,
            update_student,
            archive_student,
            pick_student_photo,
            family_bot_get_cmd,
            family_bot_set_cmd,
            remove_student_photo,
            get_student_lessons,
            get_student_finance,
            update_student_lessons_currency,
            count_student_lessons_for_link_update,
            update_student_lessons_link,
            get_student_settings_log,
            get_activity_log,
            set_window_effect,
            http_server::get_phone_link,
            http_server::get_phone_links,
            http_server::reset_phone_key,
            http_server::set_phone_server,
            telegram::tg_status,
            telegram::tg_connect,
            telegram::tg_disconnect,
            telegram::tg_test,
            telegram::tg_preferences,
            telegram::tg_bot_mode,
            homework_create,
            homework_update,
            homework_delete,
            homework_list,
            homework_check,
            homework_due_suggestion_cmd,
            commands::reviews::review_upsert,
            commands::reviews::review_delete,
            commands::reviews::review_set_visibility,
            commands::reviews::review_list,
            commands::reviews::review_for_lesson,
            commands::payremind::send_payment_reminder,
            commands::templates::payment_template_list,
            commands::templates::payment_template_upsert,
            commands::templates::payment_template_delete,
            commands::templates::payment_template_set_default,
            commands::templates::review_phrases_get,
            commands::templates::review_phrases_set,
            apply_prepaid_lessons,
            get_student_photo_data_url,
            sync_client::sync_status,
            sync_client::set_sync_host,
            sync_client::disable_sync,
            sync_client::sync_now,
            sync_client::list_overwrites,
            sync_client::restore_overwrite,
            sync_client::mark_overwrites_seen,
            sync_client::tg_chats,
            sync_client::tg_chat_code,
            sync_client::tg_chat_revoke,
        ])
        .setup(|app| {
            // Sandbox instance: mark the window and start the test harness server.
            if std::env::var_os("TUTOR_APP_DATA_DIR").is_some() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_title("🧪 ПЕСОЧНИЦА — TutorApp");
                }
                crate::testharness::spawn();
            }

            http_server::maybe_start();
            tauri::async_runtime::spawn(async { telegram::start_bot().await });
            sync_client::start_sync_loop();
            let open_item = MenuItem::with_id(app, "open", "Открыть", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new().menu(&menu).tooltip(
                if std::env::var_os("TUTOR_APP_DATA_DIR").is_some() {
                    "🧪 ПЕСОЧНИЦА — TutorApp"
                } else {
                    "TutorApp"
                },
            );
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            state
                                .scheduler_running
                                .store(false, std::sync::atomic::Ordering::Relaxed);
                        }
                        app.exit(0)
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;

            #[cfg(windows)]
            if let Err(e) = windows_toast::ensure_app_toast_identity(app.handle()) {
                eprintln!("Toast identity setup: {e}");
            }
            #[cfg(windows)]
            if let Err(e) = commands::shortcut::refresh_desktop_shortcut_if_exists(app.handle()) {
                eprintln!("Desktop shortcut setup: {e}");
            }
            // Ask once so Windows allows branded toasts.
            let _ = app.notification().request_permission();

            if let Some(state) = app.try_state::<AppState>() {
                start_scheduler(app.handle().clone(), state.scheduler_running.clone());
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
