#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod database;
mod player;

use database::{Db, History, LibraryItem};
use player::Player;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Manager, State};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    server: String,
    autoplay: bool,
}

#[tauri::command]
fn settings(db: State<'_, Db>) -> Result<Settings, String> {
    Ok(Settings {
        server: db
            .setting("server")
            .map_err(|e| e.to_string())?
            .unwrap_or_default(),
        autoplay: db
            .setting("autoplay")
            .map_err(|e| e.to_string())?
            .as_deref()
            != Some("false"),
    })
}

#[tauri::command]
fn save_settings(db: State<'_, Db>, value: Settings) -> Result<(), String> {
    let server = catalog::validate_server(&value.server)?;
    db.set_preferences(&server, value.autoplay)
        .map_err(|_| "Не удалось сохранить настройки.".into())
}

#[tauri::command]
fn history(db: State<'_, Db>) -> Result<Vec<History>, String> {
    db.history().map_err(|e| e.to_string())
}

#[tauri::command]
fn forget_history(db: State<'_, Db>, key: String) -> Result<(), String> {
    db.forget(key).map_err(|e| e.to_string())
}

#[tauri::command]
fn library(db: State<'_, Db>) -> Result<Vec<LibraryItem>, String> {
    db.library().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_library(db: State<'_, Db>, id: String, status: Option<String>) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Некорректный идентификатор тайтла.".into());
    }
    db.set_library(id, status).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Player::default())
        .manage(AtomicBool::new(false))
        .setup(|app| {
            let dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            app.manage(Db::open(&dir.join("engawa.sqlite3"))?);
            let window = app
                .get_webview_window("main")
                .ok_or("Missing main window")?;
            player::init(&window, &app.state::<Player>())?;
            tauri::async_runtime::spawn(player::monitor(app.handle().clone()));
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                if !app.state::<AtomicBool>().swap(true, Ordering::AcqRel) {
                    api.prevent_close();
                    tauri::async_runtime::spawn(async move {
                        if player::player_stop(app.state(), app.state()).await.is_err() {
                            eprintln!("event=shutdown_history_write_failed");
                        }
                        app.exit(0);
                    });
                } else {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            settings,
            save_settings,
            history,
            forget_history,
            library,
            save_library,
            catalog::catalog_snapshot,
            player::player_open,
            player::player_status,
            player::player_stop,
            player::player_control,
            player::player_surface
        ])
        .run(tauri::generate_context!())
        .expect("Engawa failed to start");
}
