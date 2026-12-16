//! Live folder watching (Phase 2): keeps the index fresh between
//! full scans. notify delivers raw OS events; this module debounces
//! them (800 ms quiet window, 5 s max batch) and applies incremental
//! index updates: create/modify upserts, delete removes, a folder
//! appearing indexes its contents, a folder vanishing removes its
//! rows. The same exclusions as a full scan apply. While a full
//! scan runs, events are dropped (the scan covers them) instead of
//! competing for the database. Watcher errors are recorded in the
//! status the Settings view shows, never hidden.

use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::db::{self, Settings};
use crate::scan;

const QUIET_WINDOW: Duration = Duration::from_millis(800);
const MAX_BATCH: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatcherStatus {
    pub enabled: bool,
    pub watching_roots: Vec<String>,
    pub last_event_at: Option<i64>,
    pub last_error: Option<String>,
}

impl WatcherStatus {
    pub fn disabled() -> Self {
        WatcherStatus {
            enabled: false,
            watching_roots: Vec::new(),
            last_event_at: None,
            last_error: None,
        }
    }
}

pub struct WatcherHandle {
    stop: Arc<AtomicBool>,
    pub status: Arc<Mutex<WatcherStatus>>,
}

impl WatcherHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for WatcherHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start watching the configured roots on a background thread.
/// `on_change(changed_count)` fires after each applied batch so the
/// UI can refresh counts/results. Returns immediately; setup errors
/// land in the shared status.
pub fn start_watcher<F>(
    db_path: PathBuf,
    settings: Settings,
    scanning: Arc<AtomicBool>,
    on_change: F,
) -> WatcherHandle
where
    F: Fn(u64) + Send + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(WatcherStatus {
        enabled: true,
        watching_roots: Vec::new(),
        last_event_at: None,
        last_error: None,
    }));
    let thread_stop = Arc::clone(&stop);
    let thread_status = Arc::clone(&status);

    std::thread::spawn(move || {
        let (sender, receiver) = mpsc::channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::recommended_watcher(sender) {
            Ok(watcher) => watcher,
            Err(error) => {
                if let Ok(mut status) = thread_status.lock() {
                    status.last_error = Some(format!("Folder watcher could not start: {error}"));
                }
                return;
            }
        };
        let mut watching: Vec<String> = Vec::new();
        for root in &settings.roots {
            if !Path::new(root).is_dir() {
                continue;
            }
            match watcher.watch(Path::new(root), RecursiveMode::Recursive) {
                Ok(()) => watching.push(root.clone()),
                Err(error) => {
                    if let Ok(mut status) = thread_status.lock() {
                        status.last_error =
                            Some(format!("Could not watch {root}: {error}"));
                    }
                }
            }
        }
        if let Ok(mut status) = thread_status.lock() {
            status.watching_roots = watching;
        }

        let mut pending: HashSet<PathBuf> = HashSet::new();
        let mut batch_started: Option<Instant> = None;
        let mut last_event: Option<Instant> = None;

        while !thread_stop.load(Ordering::SeqCst) {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(Ok(event)) => {
                    // Access-only events change nothing in the index.
                    if matches!(event.kind, notify::EventKind::Access(_)) {
                        continue;
                    }
                    if scanning.load(Ordering::SeqCst) {
                        // Paused during a full scan; it covers these.
                        continue;
                    }
                    for path in event.paths {
                        pending.insert(path);
                    }
                    if batch_started.is_none() {
                        batch_started = Some(Instant::now());
                    }
                    last_event = Some(Instant::now());
                }
                Ok(Err(error)) => {
                    if let Ok(mut status) = thread_status.lock() {
                        status.last_error = Some(format!("Folder watcher error: {error}"));
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            let quiet = last_event
                .map(|at| at.elapsed() >= QUIET_WINDOW)
                .unwrap_or(false);
            let batch_old = batch_started
                .map(|at| at.elapsed() >= MAX_BATCH)
                .unwrap_or(false);
            if !pending.is_empty() && (quiet || batch_old) {
                let paths: Vec<PathBuf> = pending.drain().collect();
                batch_started = None;
                last_event = None;
                if scanning.load(Ordering::SeqCst) {
                    continue;
                }
                let changed = apply_paths(&db_path, &settings, &paths);
                if changed > 0 {
                    if let Ok(mut status) = thread_status.lock() {
                        status.last_event_at = Some(db::now_secs());
                    }
                    on_change(changed);
                }
            }
        }
        // Dropping the watcher stops OS notifications.
        drop(watcher);
    });

    WatcherHandle { stop, status }
}

/// Apply one debounced batch to the index. Returns rows changed.
fn apply_paths(db_path: &Path, settings: &Settings, paths: &[PathBuf]) -> u64 {
    let Ok(mut conn) = db::open_database(db_path) else {
        return 0;
    };
    let mut changed: u64 = 0;
    for path in paths {
        if scan::is_excluded_path(path, &settings.roots, settings.include_project_folders) {
            continue;
        }
        let path_text = path.to_string_lossy().to_string();
        if path.is_dir() {
            if !settings.include_project_folders && scan::is_project_dir(path) {
                continue;
            }
            changed +=
                scan::index_directory(&mut conn, path, settings.include_project_folders) as u64;
            if settings.content_indexing {
                // Documents inside a new folder get their text now.
                if let Ok(candidates) = db::content_candidates(
                    &conn,
                    &crate::content::CONTENT_EXTENSIONS,
                    crate::content::CONTENT_MAX_FILE_BYTES,
                ) {
                    for (_, candidate_path, _, _, _) in candidates {
                        if Path::new(&candidate_path).starts_with(path) {
                            crate::content::index_one_file(&conn, &candidate_path);
                        }
                    }
                }
            }
        } else if path.is_file() {
            if let Some(record) = scan::scanned_file_for(path) {
                if scan::upsert_batch(&mut conn, std::slice::from_ref(&record)).is_ok() {
                    changed += 1;
                    if settings.content_indexing {
                        crate::content::index_one_file(&conn, &path_text);
                    }
                }
            }
        } else {
            // Gone: a file, or a folder renamed/deleted away.
            let was_indexed = db::path_is_indexed(&conn, &path_text);
            if was_indexed {
                let _ = db::delete_index_path(&conn, &path_text);
                changed += 1;
            }
            if let Ok(removed) = db::delete_index_under_prefix(&conn, &path_text) {
                changed += removed;
            }
        }
    }
    changed
}
