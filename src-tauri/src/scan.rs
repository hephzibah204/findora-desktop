//! Directory scanning: parallel across roots (rayon), pruned with
//! walkdir, metadata only. Nothing is moved, renamed or deleted on
//! disk; stale rows are removed from the index only.

use rayon::prelude::*;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

use crate::classify::category_for_extension;
use crate::db::{meta_set, now_secs, open_database, Settings};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub phase: String, // scanning | done | error
    pub current_root: Option<String>,
    pub files_seen: i64,
    pub files_indexed: i64,
    pub message: Option<String>,
}

pub(crate) struct ScannedFile {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) folder: String,
    pub(crate) extension: String,
    pub(crate) category: String,
    pub(crate) size_bytes: i64,
    pub(crate) modified_at: i64,
    pub(crate) created_at: Option<i64>,
}

const EXCLUDED_DIR_NAMES: [&str; 16] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "node_modules",
    ".git",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "cache",
    "caches",
    "temp",
    "tmp",
    "__pycache__",
    ".next",
];

const PROJECT_MARKERS: [&str; 4] = [".git", "package.json", "composer.json", "pyproject.toml"];

/// Default scan roots: the main user folders. Desktop/Documents/etc.
/// resolve through the OS known-folder APIs (via `dirs`), so a
/// OneDrive-backed Desktop is found correctly on Windows.
pub fn default_roots() -> Vec<String> {
    // FINDORA_SCAN_ROOTS overrides the defaults (path-separator
    // separated). Used for the WSL proof run, where the Windows
    // folders live under /mnt/c/Users/<user>/...
    if let Ok(raw) = std::env::var("FINDORA_SCAN_ROOTS") {
        let roots: Vec<String> = std::env::split_paths(&raw)
            .filter(|p| p.is_dir())
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        if !roots.is_empty() {
            return roots;
        }
    }
    let candidates = [
        dirs::desktop_dir(),
        dirs::download_dir(),
        dirs::document_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
        dirs::audio_dir(),
    ];
    let mut roots: Vec<String> = Vec::new();
    for candidate in candidates.into_iter().flatten() {
        let text = candidate.to_string_lossy().to_string();
        if candidate.is_dir() && !roots.contains(&text) {
            roots.push(text);
        }
    }
    roots
}

pub(crate) fn is_project_dir(path: &Path) -> bool {
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            if PROJECT_MARKERS.contains(&entry.file_name().to_string_lossy().as_ref()) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn should_prune(path: &Path, include_project_folders: bool) -> bool {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
        return false;
    };
    if EXCLUDED_DIR_NAMES.contains(&name.as_str()) {
        return true;
    }
    // Hidden / tool folders (.cache, .vscode, .npm, ...) are never
    // where the user's videos, documents and pictures live.
    if name.starts_with('.') {
        return true;
    }
    if !include_project_folders && is_project_dir(path) {
        return true;
    }
    false
}

fn system_time_secs(time: std::io::Result<SystemTime>) -> Option<i64> {
    let time = time.ok()?;
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => Some(duration.as_secs() as i64),
        Err(_) => Some(0),
    }
}


/// Build an index record for one file path, or None if it should
/// not be indexed (missing, not a file, Thumbs.db/desktop.ini).
pub(crate) fn scanned_file_for(path: &Path) -> Option<ScannedFile> {
    let name = path.file_name()?.to_string_lossy().to_string();
    if name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case("desktop.ini") {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Some(ScannedFile {
        path: path.to_string_lossy().to_string(),
        name,
        folder: path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        category: category_for_extension(&extension).to_string(),
        extension,
        size_bytes: metadata.len() as i64,
        modified_at: system_time_secs(metadata.modified()).unwrap_or(0),
        created_at: system_time_secs(metadata.created()),
    })
}

/// True when any path component is an excluded/tool folder, or an
/// ancestor under a scan root is a code project (when projects are
/// excluded). Used by the folder watcher so live updates respect
/// exactly the same exclusions as a full scan.
pub(crate) fn is_excluded_path(
    path: &Path,
    roots: &[String],
    include_project_folders: bool,
) -> bool {
    for component in path.components() {
        let name = component.as_os_str().to_string_lossy().to_lowercase();
        if EXCLUDED_DIR_NAMES.contains(&name.as_str()) {
            return true;
        }
        if name.starts_with('.') && name.len() > 1 {
            return true;
        }
    }
    if !include_project_folders {
        // Walk ancestors from the file up to (but not including)
        // its scan root; a project marker anywhere on that chain
        // excludes the file.
        let mut current = path.parent();
        while let Some(dir) = current {
            let dir_text = dir.to_string_lossy().to_string();
            if roots.iter().any(|root| {
                root.trim_end_matches(['\\', '/'])
                    .eq_ignore_ascii_case(dir_text.trim_end_matches(['\\', '/']))
            }) {
                break;
            }
            if is_project_dir(dir) {
                return true;
            }
            current = dir.parent();
        }
    }
    false
}

/// Index every file under one directory (watcher: folder created
/// or renamed in). Returns files indexed.
pub(crate) fn index_directory(
    conn: &mut Connection,
    dir: &Path,
    include_project_folders: bool,
) -> usize {
    let (sender, receiver) = mpsc::channel::<ScannedFile>();
    walk_root(&dir.to_string_lossy(), include_project_folders, sender);
    let batch: Vec<ScannedFile> = receiver.into_iter().collect();
    let count = batch.len();
    if !batch.is_empty() {
        let _ = upsert_batch(conn, &batch);
    }
    count
}

fn walk_root(root: &str, include_project_folders: bool, sender: mpsc::Sender<ScannedFile>) {
    let walker = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_dir() {
                return !should_prune(entry.path(), include_project_folders);
            }
            true
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        let extension = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let scanned = ScannedFile {
            path: path.to_string_lossy().to_string(),
            name,
            folder: path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            category: category_for_extension(&extension).to_string(),
            extension,
            size_bytes: metadata.len() as i64,
            modified_at: system_time_secs(metadata.modified()).unwrap_or(0),
            created_at: system_time_secs(metadata.created()),
        };
        if sender.send(scanned).is_err() {
            return; // receiver gone; stop walking
        }
    }
}

pub(crate) fn upsert_batch(conn: &mut Connection, batch: &[ScannedFile]) -> Result<(), String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO files(path, name, folder, extension, category,
                                   size_bytes, modified_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(path) DO UPDATE SET
                   name = excluded.name,
                   folder = excluded.folder,
                   extension = excluded.extension,
                   category = excluded.category,
                   size_bytes = excluded.size_bytes,
                   modified_at = excluded.modified_at,
                   created_at = excluded.created_at",
            )
            .map_err(|e| e.to_string())?;
        for file in batch {
            stmt.execute(params![
                file.path,
                file.name,
                file.folder,
                file.extension,
                file.category,
                file.size_bytes,
                file.modified_at,
                file.created_at
            ])
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())
}

/// Runs a full scan of the configured roots on the calling thread
/// (callers spawn a thread). Roots are walked in parallel; writes
/// are batched on this thread through its own SQLite connection.
pub fn run_scan<F>(
    db_path: &Path,
    settings: &Settings,
    mut on_progress: F,
) -> Result<ScanProgress, String>
where
    F: FnMut(ScanProgress),
{
    let roots: Vec<String> = settings
        .roots
        .iter()
        .filter(|root| Path::new(root).is_dir())
        .cloned()
        .collect();
    if roots.is_empty() {
        return Err(
            "No scan folders exist. Add a folder in Settings, then scan again.".to_string(),
        );
    }

    let mut conn = open_database(db_path)?;
    let (sender, receiver) = mpsc::channel::<ScannedFile>();
    let include_projects = settings.include_project_folders;
    let walk_roots = roots.clone();

    let walker = std::thread::spawn(move || {
        walk_roots.par_iter().for_each(|root| {
            walk_root(root, include_projects, sender.clone());
        });
    });

    let mut seen: HashSet<String> = HashSet::new();
    let mut batch: Vec<ScannedFile> = Vec::with_capacity(1000);
    let mut files_seen: i64 = 0;
    let mut files_indexed: i64 = 0;

    on_progress(ScanProgress {
        phase: "scanning".to_string(),
        current_root: roots.first().cloned(),
        files_seen: 0,
        files_indexed: 0,
        message: None,
    });

    while let Ok(file) = receiver.recv() {
        files_seen += 1;
        seen.insert(file.path.clone());
        batch.push(file);
        if batch.len() >= 1000 {
            files_indexed += batch.len() as i64;
            upsert_batch(&mut conn, &batch)?;
            batch.clear();
            on_progress(ScanProgress {
                phase: "scanning".to_string(),
                current_root: None,
                files_seen,
                files_indexed,
                message: None,
            });
        }
    }
    if !batch.is_empty() {
        files_indexed += batch.len() as i64;
        upsert_batch(&mut conn, &batch)?;
        batch.clear();
    }
    let _ = walker.join();

    // Incremental cleanup: index rows under a scanned root that were
    // not seen this time point at files that no longer exist.
    let normalized_roots: Vec<String> = roots
        .iter()
        .map(|root| {
            let mut text = root.replace('/', "\\").to_lowercase();
            if !text.ends_with('\\') {
                text.push('\\');
            }
            text
        })
        .collect();
    let stale: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT path FROM files")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut stale = Vec::new();
        for row in rows {
            let path = row.map_err(|e| e.to_string())?;
            let normalized = path.replace('/', "\\").to_lowercase();
            let under_root = normalized_roots
                .iter()
                .any(|root| normalized.starts_with(root.as_str()));
            if under_root && !seen.contains(&path) {
                stale.push(path);
            }
        }
        stale
    };
    if !stale.is_empty() {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare("DELETE FROM files WHERE path = ?1")
                .map_err(|e| e.to_string())?;
            for path in &stale {
                stmt.execute(params![path]).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
    }

    crate::db::prune_orphan_meta(&conn);
    meta_set(&conn, "last_scan_at", &now_secs().to_string())?;

    let done = ScanProgress {
        phase: "done".to_string(),
        current_root: None,
        files_seen,
        files_indexed,
        message: Some(format!(
            "Indexed {files_indexed} files. {} stale entries removed.",
            stale.len()
        )),
    };
    on_progress(done.clone());
    Ok(done)
}

pub fn db_path_in(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("findora-index.db")
}
