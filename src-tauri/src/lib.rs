//! Findora desktop backend.
//!
//! Working name: "Findora" has not had a trademark/domain check yet.
//! That check is owed before any public release.
//!
//! Safety rule for v1: the backend reads file metadata and previews
//! only. It never moves, renames or deletes user files. Open/reveal
//! actions are restricted to paths already present in the index.

mod classify;
mod db;
mod query;
mod scan;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{
    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
};
use tauri_plugin_opener::OpenerExt;

use db::{SearchRequest, SearchResponse, Settings, Stats};
use scan::ScanProgress;

struct AppState {
    db: Mutex<rusqlite::Connection>,
    db_path: PathBuf,
    settings: Mutex<Settings>,
    scanning: Arc<AtomicBool>,
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    mutex
        .lock()
        .map_err(|_| "Internal state is unavailable. Restart Findora.".to_string())
}

fn allow_asset_roots(app: &AppHandle, roots: &[String]) {
    // Static config covers $HOME. User-added roots elsewhere (for
    // example D:\) are allowed at runtime so previews keep working.
    for root in roots {
        let _ = app
            .asset_protocol_scope()
            .allow_directory(std::path::Path::new(root), true);
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = app.emit("focus-search", ());
    }
}

#[tauri::command]
fn get_stats(state: State<'_, AppState>) -> Result<Stats, String> {
    let conn = lock(&state.db)?;
    db::get_stats(&conn, state.scanning.load(Ordering::SeqCst))
}

#[tauri::command]
fn search_files(
    state: State<'_, AppState>,
    query: String,
    category: String,
    sort: String,
    limit: i64,
    offset: i64,
) -> Result<SearchResponse, String> {
    let conn = lock(&state.db)?;
    db::search_files(
        &conn,
        &SearchRequest {
            query,
            category,
            sort,
            limit,
            offset,
        },
    )
}

#[tauri::command]
fn start_scan(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err("A scan is already running.".to_string());
    }
    let settings = lock(&state.settings)?.clone();
    let db_path = state.db_path.clone();
    let scanning = Arc::clone(&state.scanning);
    allow_asset_roots(&app, &settings.roots);

    std::thread::spawn(move || {
        let progress_app = app.clone();
        let result = scan::run_scan(&db_path, &settings, move |progress: ScanProgress| {
            let _ = progress_app.emit("scan-progress", progress);
        });
        if let Err(message) = result {
            let _ = app.emit(
                "scan-progress",
                ScanProgress {
                    phase: "error".to_string(),
                    current_root: None,
                    files_seen: 0,
                    files_indexed: 0,
                    message: Some(message),
                },
            );
        }
        scanning.store(false, Ordering::SeqCst);
    });
    Ok(())
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(lock(&state.settings)?.clone())
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, String> {
    let roots: Vec<String> = settings
        .roots
        .iter()
        .map(|root| root.trim().to_string())
        .filter(|root| !root.is_empty())
        .collect();
    if roots.is_empty() {
        return Err("Keep at least one scan folder.".to_string());
    }
    for root in &roots {
        if !std::path::Path::new(root).is_dir() {
            return Err(format!("Folder does not exist: {root}"));
        }
    }
    let cleaned = Settings {
        roots,
        include_project_folders: settings.include_project_folders,
    };
    {
        let conn = lock(&state.db)?;
        db::save_settings(&conn, &cleaned)?;
    }
    *lock(&state.settings)? = cleaned.clone();
    allow_asset_roots(&app, &cleaned.roots);
    Ok(cleaned)
}

fn require_indexed_path(state: &State<'_, AppState>, path: &str) -> Result<(), String> {
    let conn = lock(&state.db)?;
    if !db::path_is_indexed(&conn, path) {
        return Err("That file is not in the Findora index.".to_string());
    }
    if !std::path::Path::new(path).exists() {
        return Err("That file no longer exists at its indexed location.".to_string());
    }
    Ok(())
}

#[tauri::command]
fn open_path(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    require_indexed_path(&state, &path)?;
    app.opener()
        .open_path(&path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_path(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    require_indexed_path(&state, &path)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        show_main_window(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let db_path = scan::db_path_in(&app_data_dir);
            let conn = db::open_database(&db_path)
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            let settings = db::load_settings(&conn, scan::default_roots());
            allow_asset_roots(app.handle(), &settings.roots);
            app.manage(AppState {
                db: Mutex::new(conn),
                db_path,
                settings: Mutex::new(settings),
                scanning: Arc::new(AtomicBool::new(false)),
            });

            // Ctrl+Alt+F from anywhere: show Findora and focus search.
            // If another app already owns the shortcut, Findora still
            // runs normally; the failure is logged, not fatal.
            let shortcut = Shortcut::new(
                Some(Modifiers::CONTROL | Modifiers::ALT),
                Code::KeyF,
            );
            if let Err(error) = app.global_shortcut().register(shortcut) {
                eprintln!("Findora: could not register Ctrl+Alt+F: {error}");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_stats,
            search_files,
            start_scan,
            get_settings,
            update_settings,
            open_path,
            reveal_path
        ])
        .run(tauri::generate_context!())
        .expect("error while running Findora");
}
