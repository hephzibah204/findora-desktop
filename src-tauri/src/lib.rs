//! Findora desktop backend.
//!
//! Working name: "Findora" has not had a trademark/domain check yet.
//! That check is owed before any public release. Proprietary
//! software: see LICENSE in the repository root.
//!
//! Safety rules: the library reads metadata and previews only, and
//! open/reveal are restricted to indexed paths. PC Cleanup deletes
//! only inside Rust-derived allowlisted temp/cache roots (frontend
//! sends category IDs, never paths); user files are review-only and
//! go to the Recycle Bin. Content extraction, watching, uninstall
//! validation, rename/organise manifests and scheduled cleanup all
//! enforce their rules in Rust, not in the UI. See the modules.

mod cleanup;
mod classify;
mod content;
mod db;
mod organize;
mod query;
mod scan;
mod system;
mod uninstall;
mod watcher;
mod whatsapp;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{Datelike, Timelike};
use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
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
    content_indexing: Arc<AtomicBool>,
    content_message: Mutex<Option<String>>,
    auto_cleanup_running: Arc<AtomicBool>,
    watcher: Mutex<Option<watcher::WatcherHandle>>,
    tray: Mutex<Option<tauri::tray::TrayIcon>>,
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

fn navigate(app: &AppHandle, section: &str) {
    show_main_window(app);
    let _ = app.emit("navigate", section.to_string());
}

// ------------------------------------------------------------------
// Watcher + content indexing lifecycle
// ------------------------------------------------------------------

fn restart_watcher(app: &AppHandle, state: &AppState, settings: &Settings) {
    let mut slot = match lock(&state.watcher) {
        Ok(slot) => slot,
        Err(_) => return,
    };
    if let Some(old) = slot.take() {
        old.stop();
    }
    if !settings.watch_folders {
        return;
    }
    let emit_app = app.clone();
    let handle = watcher::start_watcher(
        state.db_path.clone(),
        settings.clone(),
        Arc::clone(&state.scanning),
        move |changed| {
            let _ = emit_app.emit("index-changed", changed);
        },
    );
    *slot = Some(handle);
}

fn spawn_content_index(app: &AppHandle, state: &AppState) {
    if state.content_indexing.swap(true, Ordering::SeqCst) {
        return; // already running
    }
    let db_path = state.db_path.clone();
    let flag = Arc::clone(&state.content_indexing);
    let emit_app = app.clone();
    std::thread::spawn(move || {
        let progress_app = emit_app.clone();
        let result = content::run_content_index(&db_path, move |progress| {
            let _ = progress_app.emit("content-progress", progress);
        });
        if let Some(state) = emit_app.try_state::<AppState>() {
            if let Ok(mut message) = lock(&state.content_message) {
                *message = match &result {
                    Ok(done) => done.message.clone(),
                    Err(error) => Some(format!("Content indexing failed: {error}")),
                };
            }
        }
        flag.store(false, Ordering::SeqCst);
    });
}

fn start_scan_inner(app: &AppHandle, state: &AppState) -> Result<(), String> {
    if state.scanning.swap(true, Ordering::SeqCst) {
        return Err("A scan is already running.".to_string());
    }
    let settings = lock(&state.settings)?.clone();
    let db_path = state.db_path.clone();
    let scanning = Arc::clone(&state.scanning);
    allow_asset_roots(app, &settings.roots);
    let thread_app = app.clone();

    std::thread::spawn(move || {
        let progress_app = thread_app.clone();
        let result = scan::run_scan(&db_path, &settings, move |progress: ScanProgress| {
            let _ = progress_app.emit("scan-progress", progress);
        });
        scanning.store(false, Ordering::SeqCst);
        match result {
            Ok(_) => {
                if settings.content_indexing {
                    if let Some(state) = thread_app.try_state::<AppState>() {
                        spawn_content_index(&thread_app, &state);
                    }
                }
            }
            Err(message) => {
                let _ = thread_app.emit(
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
        }
    });
    Ok(())
}

// ------------------------------------------------------------------
// Library commands
// ------------------------------------------------------------------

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
    folder_path: Option<String>,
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
            folder_path,
        },
    )
}

#[tauri::command]
fn start_scan(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    start_scan_inner(&app, &state)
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
    if settings.auto_cleanup.weekday > 6
        || settings.auto_cleanup.hour > 23
        || settings.auto_cleanup.minute > 59
    {
        return Err("Auto-cleanup schedule time is invalid.".to_string());
    }
    let whatsapp_folder = settings
        .whatsapp_folder
        .map(|folder| folder.trim().to_string())
        .filter(|folder| !folder.is_empty());
    if let Some(folder) = &whatsapp_folder {
        if !std::path::Path::new(folder).is_dir() {
            return Err(format!("WhatsApp folder does not exist: {folder}"));
        }
    }
    let cleaned = Settings {
        roots,
        whatsapp_folder,
        ..settings
    };
    {
        let conn = lock(&state.db)?;
        db::save_settings(&conn, &cleaned)?;
    }
    *lock(&state.settings)? = cleaned.clone();
    allow_asset_roots(&app, &cleaned.roots);
    if let Some(folder) = &cleaned.whatsapp_folder {
        allow_asset_roots(&app, std::slice::from_ref(folder));
    }
    restart_watcher(&app, &state, &cleaned);
    if cleaned.content_indexing {
        spawn_content_index(&app, &state);
    }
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

/// Open/reveal are allowed for indexed files, plus WhatsApp media
/// files under the picked/detected WhatsApp folder (that view is
/// deliberately not index-dependent).
fn require_openable_path(state: &State<'_, AppState>, path: &str) -> Result<(), String> {
    if require_indexed_path(state, path).is_ok() {
        return Ok(());
    }
    let settings = lock(&state.settings)?.clone();
    let mut roots: Vec<std::path::PathBuf> = whatsapp::candidate_locations();
    if let Some(folder) = &settings.whatsapp_folder {
        roots.push(std::path::PathBuf::from(folder));
    }
    let target = std::path::Path::new(path);
    let under_whatsapp = roots.iter().any(|root| target.starts_with(root));
    if under_whatsapp && target.is_file() && !organize::is_system_path(target) {
        return Ok(());
    }
    Err("That file is not in the Findora index.".to_string())
}

#[tauri::command]
fn open_path(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    require_openable_path(&state, &path)?;
    app.opener()
        .open_path(&path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_path(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    require_openable_path(&state, &path)?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_watcher_status(state: State<'_, AppState>) -> Result<watcher::WatcherStatus, String> {
    let settings = lock(&state.settings)?.clone();
    if !settings.watch_folders {
        return Ok(watcher::WatcherStatus::disabled());
    }
    let slot = lock(&state.watcher)?;
    match slot.as_ref() {
        Some(handle) => Ok(handle
            .status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_else(|_| watcher::WatcherStatus::disabled())),
        None => Ok(watcher::WatcherStatus {
            enabled: true,
            watching_roots: Vec::new(),
            last_event_at: None,
            last_error: Some("Folder watcher is not running.".to_string()),
        }),
    }
}

#[tauri::command]
fn get_content_status(state: State<'_, AppState>) -> Result<content::ContentStatus, String> {
    let settings = lock(&state.settings)?.clone();
    let conn = lock(&state.db)?;
    let (indexed_count, pending_count) = db::content_counts(
        &conn,
        &content::CONTENT_EXTENSIONS,
        content::CONTENT_MAX_FILE_BYTES,
    );
    Ok(content::ContentStatus {
        indexing: state.content_indexing.load(Ordering::SeqCst),
        enabled: settings.content_indexing,
        indexed_count,
        pending_count,
        message: lock(&state.content_message)?.clone(),
    })
}

#[tauri::command]
fn reindex_content(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let settings = lock(&state.settings)?.clone();
    if !settings.content_indexing {
        return Err(
            "Content indexing is off. Turn it on in Settings to search inside documents."
                .to_string(),
        );
    }
    spawn_content_index(&app, &state);
    Ok(())
}

#[tauri::command]
fn disk_map(state: State<'_, AppState>, path: Option<String>) -> Result<db::DiskMap, String> {
    let settings = lock(&state.settings)?.clone();
    let conn = lock(&state.db)?;
    db::disk_map(&conn, path.as_deref(), &settings.roots)
}

// ------------------------------------------------------------------
// Collections, tags, favourites, notes
// ------------------------------------------------------------------

#[tauri::command]
fn list_collections(state: State<'_, AppState>) -> Result<Vec<db::Collection>, String> {
    let conn = lock(&state.db)?;
    db::list_collections(&conn)
}

#[tauri::command]
fn create_collection(
    state: State<'_, AppState>,
    name: String,
    query: String,
) -> Result<Vec<db::Collection>, String> {
    let conn = lock(&state.db)?;
    db::create_collection(&conn, &name, &query)?;
    db::list_collections(&conn)
}

#[tauri::command]
fn update_collection(
    state: State<'_, AppState>,
    id: i64,
    name: String,
    query: String,
) -> Result<Vec<db::Collection>, String> {
    let conn = lock(&state.db)?;
    db::update_collection(&conn, id, &name, &query)?;
    db::list_collections(&conn)
}

#[tauri::command]
fn delete_collection(
    state: State<'_, AppState>,
    id: i64,
) -> Result<Vec<db::Collection>, String> {
    let conn = lock(&state.db)?;
    db::delete_collection(&conn, id)?;
    db::list_collections(&conn)
}

#[tauri::command]
fn set_favourite(
    state: State<'_, AppState>,
    path: String,
    favourite: bool,
) -> Result<(), String> {
    require_indexed_path(&state, &path)?;
    let conn = lock(&state.db)?;
    db::set_favourite(&conn, &path, favourite)
}

#[tauri::command]
fn add_tag(
    state: State<'_, AppState>,
    path: String,
    tag: String,
) -> Result<Vec<String>, String> {
    require_indexed_path(&state, &path)?;
    let conn = lock(&state.db)?;
    db::add_tag(&conn, &path, &tag)
}

#[tauri::command]
fn remove_tag(
    state: State<'_, AppState>,
    path: String,
    tag: String,
) -> Result<Vec<String>, String> {
    let conn = lock(&state.db)?;
    db::remove_tag(&conn, &path, &tag)
}

#[tauri::command]
fn set_note(state: State<'_, AppState>, path: String, note: String) -> Result<(), String> {
    require_indexed_path(&state, &path)?;
    let conn = lock(&state.db)?;
    db::set_note(&conn, &path, &note)
}

// ------------------------------------------------------------------
// Batch rename / organise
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
async fn preview_rename(
    state: State<'_, AppState>,
    paths: Vec<String>,
    pattern: String,
    find: String,
    replace: String,
) -> Result<Vec<organize::RenamePreviewItem>, String> {
    let db_path = state.db_path.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::preview_rename(&conn, &paths, &pattern, &find, &replace)
    })
    .await
}

#[tauri::command]
async fn apply_rename(
    state: State<'_, AppState>,
    paths: Vec<String>,
    pattern: String,
    find: String,
    replace: String,
) -> Result<organize::MoveResult, String> {
    let db_path = state.db_path.clone();
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::apply_rename(&conn, &app_data_dir, &paths, &pattern, &find, &replace)
    })
    .await
}

#[tauri::command]
async fn undo_rename(state: State<'_, AppState>) -> Result<organize::MoveResult, String> {
    let db_path = state.db_path.clone();
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::undo_batch(&conn, &app_data_dir, "rename")
    })
    .await
}

#[tauri::command]
async fn preview_organise(
    state: State<'_, AppState>,
    paths: Vec<String>,
    target: String,
) -> Result<Vec<organize::OrganisePreviewItem>, String> {
    let db_path = state.db_path.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::preview_organise(&conn, &paths, &target)
    })
    .await
}

#[tauri::command]
async fn apply_organise(
    state: State<'_, AppState>,
    paths: Vec<String>,
    target: String,
) -> Result<organize::MoveResult, String> {
    let db_path = state.db_path.clone();
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::apply_organise(&conn, &app_data_dir, &paths, &target)
    })
    .await
}

#[tauri::command]
async fn undo_organise(state: State<'_, AppState>) -> Result<organize::MoveResult, String> {
    let db_path = state.db_path.clone();
    let app_data_dir = state.app_data_dir.clone();
    run_blocking(move || {
        let conn = db::open_database(&db_path)?;
        organize::undo_batch(&conn, &app_data_dir, "organise")
    })
    .await
}

#[tauri::command]
fn default_organise_target() -> String {
    organize::default_organise_target()
}

// ------------------------------------------------------------------
// PC Cleanup / optimizer commands. Heavy work runs on blocking
// threads so the window stays responsive.
// ------------------------------------------------------------------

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

#[derive(Serialize)]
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

// ------------------------------------------------------------------
// Uninstaller
// ------------------------------------------------------------------

#[tauri::command]
async fn list_programs() -> Result<Vec<uninstall::InstalledProgram>, String> {
    run_blocking(|| Ok(uninstall::list_programs())).await
}

#[tauri::command]
async fn uninstall_program(id: String) -> Result<String, String> {
    run_blocking(move || uninstall::uninstall_program(&id)).await
}

#[tauri::command]
async fn scan_leftovers(
    name: String,
    publisher: Option<String>,
    install_location: Option<String>,
) -> Result<Vec<uninstall::LeftoverFolder>, String> {
    run_blocking(move || {
        Ok(uninstall::scan_leftovers(
            &name,
            publisher.as_deref(),
            install_location.as_deref(),
        ))
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrashLeftoversResult {
    trashed_count: u64,
    freed_bytes: u64,
    failures: Vec<String>,
}

#[tauri::command]
async fn trash_leftovers(
    name: String,
    publisher: Option<String>,
    install_location: Option<String>,
    selected_paths: Vec<String>,
) -> Result<TrashLeftoversResult, String> {
    run_blocking(move || {
        let (trashed_count, freed_bytes, failures) = uninstall::trash_leftovers(
            &name,
            publisher.as_deref(),
            install_location.as_deref(),
            &selected_paths,
        )?;
        Ok(TrashLeftoversResult {
            trashed_count,
            freed_bytes,
            failures,
        })
    })
    .await
}

// ------------------------------------------------------------------
// Scheduled auto-cleanup
// ------------------------------------------------------------------

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AutoCleanupEvent {
    freed_bytes: u64,
    skipped_count: u64,
    message: String,
}

/// Run the scheduled categories now (allowlist-filtered in
/// cleanup.rs), record history, notify the UI. Shared by the
/// scheduler thread and the manual "run now" button.
fn run_scheduled_cleanup(
    app: &AppHandle,
    state: &AppState,
    trigger: &str,
) -> Result<cleanup::CleanResult, String> {
    if state.auto_cleanup_running.swap(true, Ordering::SeqCst) {
        return Err("A scheduled cleanup is already running.".to_string());
    }
    let settings = lock(&state.settings)?.clone();
    let categories = cleanup::scheduled_categories(&settings.auto_cleanup.category_ids);
    let result = if categories.is_empty() {
        Err("No scheduled-cleanup categories are selected.".to_string())
    } else {
        cleanup::clean_junk(&categories)
    };
    state.auto_cleanup_running.store(false, Ordering::SeqCst);
    let result = result?;

    let skipped: u64 = result.results.iter().map(|r| r.skipped_count).sum();
    let detail = result
        .results
        .iter()
        .map(|r| {
            format!(
                "{}: freed {} bytes, {} deleted, {} skipped",
                r.label, r.freed_bytes, r.deleted_count, r.skipped_count
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    if let Ok(conn) = lock(&state.db) {
        let _ = db::record_cleanup_history(
            &conn,
            trigger,
            &categories,
            result.total_freed_bytes,
            skipped,
            &detail,
        );
    }
    let _ = app.emit(
        "auto-cleanup-done",
        AutoCleanupEvent {
            freed_bytes: result.total_freed_bytes,
            skipped_count: skipped,
            message: format!(
                "Scheduled cleanup finished. Freed {} bytes across {} categories.",
                result.total_freed_bytes,
                categories.len()
            ),
        },
    );
    Ok(result)
}

#[tauri::command]
async fn run_scheduled_cleanup_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<cleanup::CleanResult, String> {
    // Runs on a blocking thread via the async runtime; the work
    // itself is the same allowlisted clean the scheduler performs.
    let settings = lock(&state.settings)?.clone();
    let categories = cleanup::scheduled_categories(&settings.auto_cleanup.category_ids);
    if categories.is_empty() {
        return Err("No scheduled-cleanup categories are selected.".to_string());
    }
    if state
        .auto_cleanup_running
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return Err("A scheduled cleanup is already running.".to_string());
    }
    let clean_result =
        run_blocking(move || cleanup::clean_junk(&categories.clone())).await;
    state
        .auto_cleanup_running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let result = clean_result?;
    let skipped: u64 = result.results.iter().map(|r| r.skipped_count).sum();
    let detail = result
        .results
        .iter()
        .map(|r| {
            format!(
                "{}: freed {} bytes, {} deleted, {} skipped",
                r.label, r.freed_bytes, r.deleted_count, r.skipped_count
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    let categories = cleanup::scheduled_categories(&settings.auto_cleanup.category_ids);
    if let Ok(conn) = lock(&state.db) {
        let _ = db::record_cleanup_history(
            &conn,
            "manual",
            &categories,
            result.total_freed_bytes,
            skipped,
            &detail,
        );
    }
    let _ = app.emit(
        "auto-cleanup-done",
        AutoCleanupEvent {
            freed_bytes: result.total_freed_bytes,
            skipped_count: skipped,
            message: "Scheduled categories cleaned now.".to_string(),
        },
    );
    Ok(result)
}

#[tauri::command]
fn list_cleanup_history(
    state: State<'_, AppState>,
) -> Result<Vec<db::CleanupHistoryEntry>, String> {
    let conn = lock(&state.db)?;
    db::list_cleanup_history(&conn, 30)
}

fn spawn_auto_cleanup_scheduler(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        let Some(state) = app.try_state::<AppState>() else {
            continue;
        };
        let Ok(settings) = lock(&state.settings).map(|s| s.clone()) else {
            continue;
        };
        let schedule = &settings.auto_cleanup;
        let now = chrono::Local::now();
        let today = now.format("%Y-%m-%d").to_string();
        let last_run_day = lock(&state.db)
            .ok()
            .and_then(|conn| db::meta_get(&conn, "last_auto_cleanup_day"));
        let due = cleanup::auto_cleanup_due(
            schedule.enabled,
            schedule.weekday,
            schedule.hour,
            schedule.minute,
            now.weekday().num_days_from_sunday(),
            now.hour(),
            now.minute(),
            last_run_day.as_deref(),
            &today,
        );
        if due {
            // Mark the day first so a failure cannot loop every
            // minute; the history records what actually happened.
            if let Ok(conn) = lock(&state.db) {
                let _ = db::meta_set(&conn, "last_auto_cleanup_day", &today);
            }
            let _ = run_scheduled_cleanup(&app, &state, "scheduled");
        }
    });
}

// ------------------------------------------------------------------
// WhatsApp media
// ------------------------------------------------------------------

#[tauri::command]
async fn whatsapp_media(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<whatsapp::WhatsAppMedia, String> {
    let settings = lock(&state.settings)?.clone();
    let picked = settings.whatsapp_folder.clone();
    let media = run_blocking(move || Ok(whatsapp::whatsapp_media(picked.as_deref()))).await?;
    if let Some(root) = &media.root {
        if media.found {
            allow_asset_roots(&app, std::slice::from_ref(root));
        }
    }
    Ok(media)
}

// ------------------------------------------------------------------
// Tray
// ------------------------------------------------------------------

fn build_tray(app: &AppHandle) -> Result<tauri::tray::TrayIcon, Box<dyn std::error::Error>> {
    let open = MenuItem::with_id(app, "open", "Open Findora", true, None::<&str>)?;
    let scan = MenuItem::with_id(app, "scan", "Scan now", true, None::<&str>)?;
    let cleanup = MenuItem::with_id(app, "cleanup", "PC Cleanup", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &scan, &cleanup, &quit])?;

    let mut builder = TrayIconBuilder::with_id("findora-main")
        .tooltip("Findora — every file, one place")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => navigate(app, "library"),
            "cleanup" => navigate(app, "cleanup"),
            "scan" => {
                navigate(app, "library");
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = start_scan_inner(app, &state);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    Ok(builder.build(app)?)
}

/// Headless proof mode: `findora --scan` indexes the configured
/// roots and prints category counts; `findora --search <query>`
/// prints matches. No window is created. This lets the engine be
/// proven on machines where the GUI cannot map (for example WSLg
/// sessions that never surface the window on the Windows desktop).
fn run_cli(args: &[String]) -> Option<i32> {
    let scan = args.iter().any(|arg| arg == "--scan");
    let search_at = args.iter().position(|arg| arg == "--search");
    if !scan && search_at.is_none() {
        return None;
    }
    let db_path = std::env::var("FINDORA_DB").map(PathBuf::from).unwrap_or_else(|_| {
        let home = std::env::var("HOME").unwrap_or_default();
        PathBuf::from(home)
            .join(".local/share/ng.findora.desktop/findora-index.db")
    });
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let settings = Settings::with_roots(scan::default_roots());
    if scan {
        println!("Findora scan roots:");
        for root in &settings.roots {
            println!("  {root}");
        }
        match scan::run_scan(&db_path, &settings, |progress| {
            if progress.phase == "scanning" && progress.files_seen % 2000 == 0 {
                println!("  scanning... {} files seen", progress.files_seen);
            }
        }) {
            Ok(done) => println!(
                "Scan done: {} files indexed. {}",
                done.files_indexed,
                done.message.unwrap_or_default()
            ),
            Err(error) => {
                eprintln!("Scan failed: {error}");
                return Some(1);
            }
        }
    }
    let conn = match db::open_database(&db_path) {
        Ok(conn) => conn,
        Err(error) => {
            eprintln!("Could not open index: {error}");
            return Some(1);
        }
    };
    if scan {
        match db::get_stats(&conn, false) {
            Ok(stats) => {
                println!("Total indexed: {} files", stats.total_count);
                for category in &stats.categories {
                    println!("  {}: {}", category.category, category.count);
                }
            }
            Err(error) => eprintln!("Stats failed: {error}"),
        }
    }
    if let Some(at) = search_at {
        let query = args.get(at + 1).cloned().unwrap_or_default();
        let request = SearchRequest {
            query: query.clone(),
            category: "all".to_string(),
            sort: "modified".to_string(),
            limit: 20,
            offset: 0,
            folder_path: None,
        };
        match db::search_files(&conn, &request) {
            Ok(response) => {
                println!("Search '{query}': {} matches", response.total);
                for item in &response.items {
                    println!("  {}  [{}]", item.name, item.path);
                }
            }
            Err(error) => {
                eprintln!("Search failed: {error}");
                return Some(1);
            }
        }
    }
    Some(0)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = run_cli(&args) {
        std::process::exit(code);
    }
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
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Close-to-tray is opt-in (default off): only hide
                // when Abiodun turned it on in Settings.
                let close_to_tray = window
                    .app_handle()
                    .try_state::<AppState>()
                    .and_then(|state| {
                        lock(&state.settings)
                            .map(|settings| settings.close_to_tray)
                            .ok()
                    })
                    .unwrap_or(false);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let db_path = scan::db_path_in(&app_data_dir);
            let conn = db::open_database(&db_path)
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            let settings = db::load_settings(&conn, scan::default_roots());
            allow_asset_roots(app.handle(), &settings.roots);
            if let Some(folder) = &settings.whatsapp_folder {
                allow_asset_roots(app.handle(), std::slice::from_ref(folder));
            }
            app.manage(AppState {
                db: Mutex::new(conn),
                db_path,
                app_data_dir: app_data_dir.clone(),
                settings: Mutex::new(settings.clone()),
                scanning: Arc::new(AtomicBool::new(false)),
                content_indexing: Arc::new(AtomicBool::new(false)),
                content_message: Mutex::new(None),
                auto_cleanup_running: Arc::new(AtomicBool::new(false)),
                watcher: Mutex::new(None),
                tray: Mutex::new(None),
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

            // Tray icon: kept alive in AppState (dropping it would
            // remove the icon). Failure is logged, not fatal.
            match build_tray(app.handle()) {
                Ok(tray) => {
                    if let Some(state) = app.try_state::<AppState>() {
                        if let Ok(mut slot) = lock(&state.tray) {
                            *slot = Some(tray);
                        }
                    }
                }
                Err(error) => eprintln!("Findora: could not create tray icon: {error}"),
            }

            if let Some(state) = app.try_state::<AppState>() {
                restart_watcher(app.handle(), &state, &settings);
                if settings.content_indexing {
                    spawn_content_index(app.handle(), &state);
                }
            }
            spawn_auto_cleanup_scheduler(app.handle().clone());
            // Some Linux compositors (notably WSLg) do not map the
            // window from config alone; show and focus explicitly.
            show_main_window(app.handle());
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
            get_watcher_status,
            get_content_status,
            reindex_content,
            disk_map,
            list_collections,
            create_collection,
            update_collection,
            delete_collection,
            set_favourite,
            add_tag,
            remove_tag,
            set_note,
            preview_rename,
            apply_rename,
            undo_rename,
            preview_organise,
            apply_organise,
            undo_organise,
            default_organise_target,
            get_system_overview,
            end_process,
            scan_junk,
            clean_junk,
            list_startup_apps,
            set_startup_enabled,
            scan_duplicates,
            trash_duplicates,
            open_recycle_bin,
            list_programs,
            uninstall_program,
            scan_leftovers,
            trash_leftovers,
            run_scheduled_cleanup_now,
            list_cleanup_history,
            whatsapp_media
        ])
        .run(tauri::generate_context!())
        .expect("error while running Findora");
}
