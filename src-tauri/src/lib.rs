//! Findora desktop backend.
//!
//! Working name: "Findora" has not had a trademark/domain check yet.
//! That check is owed before any public release.
//!
//! Safety rules: the library reads metadata and previews only, and
//! open/reveal are restricted to indexed paths. PC Cleanup deletes
//! only inside Rust-derived allowlisted temp/cache roots (frontend
//! sends category IDs, never paths); user files are review-only and
//! go to the Recycle Bin. See cleanup.rs and system.rs.

mod cleanup;
mod classify;
mod db;
mod query;
mod scan;
mod system;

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
    app_data_dir: PathBuf,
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


// ------------------------------------------------------------------
// PC Cleanup / optimizer commands. Heavy work runs on blocking
// threads so the window stays responsive.
// ------------------------------------------------------------------

async fn run_blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| format!("Background task failed: {e}"))?
}

#[tauri::command]
async fn get_system_overview() -> Result<system::SystemOverview, String> {
    run_blocking(|| Ok(system::system_overview())).await
}

#[tauri::command]
async fn end_process(pid: u32, name: String) -> Result<String, String> {
    run_blocking(move || system::end_process(pid, &name)).await
}

#[tauri::command]
async fn scan_junk() -> Result<cleanup::JunkScanResult, String> {
    run_blocking(|| Ok(cleanup::scan_junk())).await
}

#[tauri::command]
async fn clean_junk(category_ids: Vec<String>) -> Result<cleanup::CleanResult, String> {
    run_blocking(move || cleanup::clean_junk(&category_ids)).await
}

#[tauri::command]
async fn list_startup_apps(
    state: State<'_, AppState>,
) -> Result<Vec<system::StartupApp>, String> {
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || Ok(system::list_startup_apps(&app_data_dir))).await
}

#[tauri::command]
async fn set_startup_enabled(
    state: State<'_, AppState>,
    name: String,
    enabled: bool,
) -> Result<Vec<system::StartupApp>, String> {
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || system::set_startup_enabled(&app_data_dir, &name, enabled)).await
}

#[tauri::command]
async fn scan_duplicates(
    state: State<'_, AppState>,
) -> Result<cleanup::DuplicateScanResult, String> {
    let db_path = state.db_path.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        let candidates =
            db::duplicate_candidates(&conn, cleanup::DUPLICATE_MIN_SIZE_BYTES)?;
        Ok(cleanup::scan_duplicates(candidates))
    })
    .await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TrashDuplicatesResult {
    trashed_count: u64,
    freed_bytes: u64,
    failures: Vec<String>,
}

/// Move selected duplicates to the Recycle Bin. Rust re-verifies
/// every group: keep-one rule, indexed paths, and a fresh blake3
/// hash of every copy, so stale or forged frontend data cannot
/// trash a file that is not a proven duplicate.
#[tauri::command]
async fn trash_duplicates(
    state: State<'_, AppState>,
    groups: Vec<cleanup::DuplicateTrashGroup>,
) -> Result<TrashDuplicatesResult, String> {
    let db_path = state.db_path.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        let mut trashed_count: u64 = 0;
        let mut freed_bytes: u64 = 0;
        let mut failures: Vec<String> = Vec::new();
        for group in &groups {
            if let Err(message) =
                cleanup::validate_keep_one(&group.all_paths, &group.selected_paths)
            {
                failures.push(message);
                continue;
            }
            // Re-hash every copy in the group before touching any.
            let mut verified = true;
            for path in &group.all_paths {
                if !db::path_is_indexed(&conn, path) {
                    failures.push(format!("Not in the Findora index: {path}"));
                    verified = false;
                    break;
                }
                match cleanup::hash_file(std::path::Path::new(path)) {
                    Ok(hash) if hash == group.hash => {}
                    Ok(_) => {
                        failures.push(format!(
                            "File changed since the duplicate scan, left alone: {path}"
                        ));
                        verified = false;
                        break;
                    }
                    Err(error) => {
                        failures.push(format!("Could not verify {path}: {error}"));
                        verified = false;
                        break;
                    }
                }
            }
            if !verified {
                continue;
            }
            for path in &group.selected_paths {
                match trash::delete(path) {
                    Ok(()) => {
                        trashed_count += 1;
                        freed_bytes += group.size_bytes.max(0) as u64;
                        let _ = db::delete_index_path(&conn, path);
                    }
                    Err(error) => {
                        failures.push(format!("Could not move to Recycle Bin: {path} ({error})"))
                    }
                }
            }
        }
        Ok(TrashDuplicatesResult {
            trashed_count,
            freed_bytes,
            failures,
        })
    })
    .await
}

#[tauri::command]
fn open_recycle_bin() -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg("shell:RecycleBinFolder")
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open the Recycle Bin: {e}"))
    }
    #[cfg(not(windows))]
    {
        Err("The Recycle Bin is Windows-only.".to_string())
    }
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
                app_data_dir: app_data_dir.clone(),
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
            reveal_path,
            get_system_overview,
            end_process,
            scan_junk,
            clean_junk,
            list_startup_apps,
            set_startup_enabled,
            scan_duplicates,
            trash_duplicates,
            open_recycle_bin
        ])
        .run(tauri::generate_context!())
        .expect("error while running Findora");
}
