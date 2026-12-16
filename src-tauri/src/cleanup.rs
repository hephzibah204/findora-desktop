//! PC Cleanup: junk scan/clean and duplicate detection.
//!
//! Safety model (non-negotiable):
//! - Deletion only ever touches an allowlist of known temp/cache
//!   roots derived here in Rust from category IDs. The frontend
//!   sends category IDs only, never paths, for cleanup.
//! - Every file is validated to stay under its category root
//!   (canonical path check) before deletion. Symlinks/junctions are
//!   never followed, the root itself is never deleted, and locked
//!   files are skipped and counted, never forced.
//! - User files are never auto-selected. Old installers in Downloads
//!   are review-only (unchecked by default) and, if the user selects
//!   them, go to the Recycle Bin, not permanent deletion.
//! - Duplicates go to the Recycle Bin and at least one copy per
//!   group must remain (enforced here, not just in the UI).
//! - The Recycle Bin category is scan-only: its size/count are shown
//!   and the user empties it in Explorer. Findora does not call the
//!   shell empty-bin API in this version.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use walkdir::WalkDir;

const DAY_SECS: u64 = 24 * 60 * 60;
/// Temp files younger than this may belong to a running installer or
/// app, so cleanup leaves them alone and says so.
const TEMP_MIN_AGE_SECS: u64 = DAY_SECS;
const OLD_INSTALLER_MIN_AGE_SECS: u64 = 90 * DAY_SECS;
const INSTALLER_EXTENSIONS: [&str; 5] = ["exe", "msi", "msix", "appx", "appxbundle"];

/// Duplicate hashing caps. Reported honestly in the result when hit.
pub const DUPLICATE_MAX_FILES_HASHED: usize = 500;
pub const DUPLICATE_MAX_BYTES_HASHED: u64 = 2 * 1024 * 1024 * 1024;
pub const DUPLICATE_MIN_SIZE_BYTES: i64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JunkCategory {
    pub id: String,
    pub label: String,
    pub description: String,
    pub safety_note: String,
    pub default_selected: bool,
    /// Review-only categories hold user files: unchecked by default,
    /// and cleaning moves them to the Recycle Bin.
    pub review_only: bool,
    /// Scan-only categories are measured but never cleaned by Findora.
    pub scan_only: bool,
    pub size_bytes: u64,
    pub file_count: u64,
    pub skipped_count: u64,
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JunkScanResult {
    pub categories: Vec<JunkCategory>,
    pub total_reclaimable_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanCategoryResult {
    pub id: String,
    pub label: String,
    pub freed_bytes: u64,
    pub deleted_count: u64,
    pub skipped_count: u64,
    pub skipped_bytes: u64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub results: Vec<CleanCategoryResult>,
    pub total_freed_bytes: u64,
}

struct CategoryDef {
    id: &'static str,
    label: &'static str,
    description: &'static str,
    safety_note: &'static str,
    default_selected: bool,
    review_only: bool,
    scan_only: bool,
    min_age_secs: Option<u64>,
    max_depth: Option<usize>,
}

const CATEGORY_DEFS: &[CategoryDef] = &[
    CategoryDef {
        id: "user_temp",
        label: "User temp files",
        description: "Temporary files apps left in your user Temp folder.",
        safety_note: "Only files older than 24 hours. Files in use are skipped.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: Some(TEMP_MIN_AGE_SECS),
        max_depth: None,
    },
    CategoryDef {
        id: "windows_temp",
        label: "Windows temp files",
        description: "Temporary files in the Windows Temp folder.",
        safety_note: "Only files older than 24 hours. Some need administrator rights and will be skipped and counted.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: Some(TEMP_MIN_AGE_SECS),
        max_depth: None,
    },
    CategoryDef {
        id: "thumbnail_cache",
        label: "Thumbnail cache",
        description: "Explorer thumbnail and icon caches. Windows rebuilds them as needed.",
        safety_note: "Only thumbcache/iconcache database files. Locked files are skipped.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: Some(1),
    },
    CategoryDef {
        id: "directx_shader_cache",
        label: "DirectX shader cache",
        description: "Compiled graphics shaders Windows and games can rebuild.",
        safety_note: "Rebuilt automatically. The first game launch after cleaning may compile shaders again.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "crash_dumps",
        label: "Crash dumps & error reports",
        description: "Crash dumps and Windows Error Reporting archives.",
        safety_note: "Only useful for diagnosing crashes. Safe to remove if you are not debugging one.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "chrome_cache",
        label: "Chrome cache",
        description: "Cached web files for all Chrome profiles. History, passwords and bookmarks are not touched.",
        safety_note: "Close Chrome first for a full clean; locked files are skipped. Sites may load slower once afterwards.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "edge_cache",
        label: "Edge cache",
        description: "Cached web files for all Edge profiles. History, passwords and favourites are not touched.",
        safety_note: "Close Edge first for a full clean; locked files are skipped. Sites may load slower once afterwards.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "firefox_cache",
        label: "Firefox cache",
        description: "Cached web files for all Firefox profiles. History, passwords and bookmarks are not touched.",
        safety_note: "Close Firefox first for a full clean; locked files are skipped. Sites may load slower once afterwards.",
        default_selected: true,
        review_only: false,
        scan_only: false,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "recycle_bin",
        label: "Recycle Bin",
        description: "Files already in the Recycle Bin, across all drives.",
        safety_note: "Scan-only in Findora: review and empty it in Explorer so nothing is removed unseen.",
        default_selected: false,
        review_only: true,
        scan_only: true,
        min_age_secs: None,
        max_depth: None,
    },
    CategoryDef {
        id: "old_installers",
        label: "Old installers in Downloads",
        description: "Installer files (.exe, .msi, .msix, .appx) sitting in Downloads for over 90 days.",
        safety_note: "These are your files, so this is unchecked by default. If you select it, they move to the Recycle Bin, not permanent deletion.",
        default_selected: false,
        review_only: true,
        scan_only: false,
        min_age_secs: Some(OLD_INSTALLER_MIN_AGE_SECS),
        max_depth: Some(1),
    },
];

fn category_def(id: &str) -> Option<&'static CategoryDef> {
    CATEGORY_DEFS.iter().find(|def| def.id == id)
}

/// Pure path guard: `path` must be strictly inside `root`.
/// The root itself is never deletable.
pub fn is_within_root(root: &Path, path: &Path) -> bool {
    path != root && path.starts_with(root)
}

fn local_app_data() -> Option<PathBuf> {
    dirs::data_local_dir()
}

fn browser_cache_roots(user_data: PathBuf) -> Vec<PathBuf> {
    // Enumerate profile folders server-side: "Default", "Profile *",
    // "Guest Profile". Only known cache subfolders are returned.
    let mut roots = Vec::new();
    let Ok(entries) = std::fs::read_dir(&user_data) else {
        return roots;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let is_profile = name == "Default"
            || name == "Guest Profile"
            || name.starts_with("Profile ");
        if !is_profile {
            continue;
        }
        let profile = entry.path();
        if !profile.is_dir() {
            continue;
        }
        for sub in [
            Path::new("Cache").join("Cache_Data"),
            PathBuf::from("Code Cache"),
            PathBuf::from("GPUCache"),
        ] {
            roots.push(profile.join(sub));
        }
    }
    roots
}

fn firefox_cache_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let Some(local) = local_app_data() else {
        return roots;
    };
    let profiles = local.join("Mozilla").join("Firefox").join("Profiles");
    if let Ok(entries) = std::fs::read_dir(&profiles) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                roots.push(entry.path().join("cache2"));
            }
        }
    }
    roots
}

/// The allowlist. Roots are derived here from the category ID only;
/// nothing the frontend sends can add or change a root.
fn roots_for(id: &str) -> Vec<PathBuf> {
    let local = local_app_data();
    match id {
        "user_temp" => {
            let mut roots = vec![std::env::temp_dir()];
            if let Some(local) = &local {
                roots.push(local.join("Temp"));
            }
            roots
        }
        "windows_temp" => {
            let system_root = std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            vec![system_root.join("Temp")]
        }
        "thumbnail_cache" => local
            .map(|l| vec![l.join("Microsoft").join("Windows").join("Explorer")])
            .unwrap_or_default(),
        "directx_shader_cache" => local
            .map(|l| vec![l.join("D3DSCache")])
            .unwrap_or_default(),
        "crash_dumps" => {
            let mut roots = Vec::new();
            if let Some(local) = &local {
                roots.push(local.join("CrashDumps"));
                roots.push(
                    local
                        .join("Microsoft")
                        .join("Windows")
                        .join("WER")
                        .join("ReportArchive"),
                );
                roots.push(
                    local
                        .join("Microsoft")
                        .join("Windows")
                        .join("WER")
                        .join("ReportQueue"),
                );
            }
            let program_data = std::env::var_os("ProgramData")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
            roots.push(
                program_data
                    .join("Microsoft")
                    .join("Windows")
                    .join("WER")
                    .join("ReportArchive"),
            );
            roots.push(
                program_data
                    .join("Microsoft")
                    .join("Windows")
                    .join("WER")
                    .join("ReportQueue"),
            );
            roots
        }
        "chrome_cache" => local
            .map(|l| {
                browser_cache_roots(
                    l.join("Google").join("Chrome").join("User Data"),
                )
            })
            .unwrap_or_default(),
        "edge_cache" => local
            .map(|l| {
                browser_cache_roots(
                    l.join("Microsoft").join("Edge").join("User Data"),
                )
            })
            .unwrap_or_default(),
        "firefox_cache" => firefox_cache_roots(),
        "old_installers" => dirs::download_dir().map(|d| vec![d]).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Pure filter for the review-only installer category.
pub fn is_old_installer(extension: &str, age_secs: u64) -> bool {
    INSTALLER_EXTENSIONS.contains(&extension.to_lowercase().as_str())
        && age_secs >= OLD_INSTALLER_MIN_AGE_SECS
}

fn file_age_secs(metadata: &std::fs::Metadata) -> Option<u64> {
    let modified = metadata.modified().ok()?;
    SystemTime::now()
        .duration_since(modified)
        .map(|d: Duration| d.as_secs())
        .ok()
}

fn accept_file(def: &CategoryDef, path: &Path, metadata: &std::fs::Metadata) -> bool {
    if let Some(min_age) = def.min_age_secs {
        match file_age_secs(metadata) {
            Some(age) if age >= min_age => {}
            _ => return false,
        }
    }
    match def.id {
        "thumbnail_cache" => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            (name.starts_with("thumbcache_") || name.starts_with("iconcache_"))
                && name.ends_with(".db")
        }
        "old_installers" => {
            let extension = path
                .extension()
                .map(|e| e.to_string_lossy().to_string())
                .unwrap_or_default();
            let age = file_age_secs(metadata).unwrap_or(0);
            is_old_installer(&extension, age)
        }
        _ => true,
    }
}

struct Collected {
    files: Vec<(PathBuf, PathBuf, u64)>, // (root, file, size)
    dirs: Vec<(PathBuf, PathBuf)>,       // (root, dir)
    skipped_count: u64,
}

/// Walk a category's allowlisted roots. Symlinks/junctions are never
/// followed or collected; unreadable entries count as skipped.
fn collect(def: &CategoryDef) -> Collected {
    let mut collected = Collected {
        files: Vec::new(),
        dirs: Vec::new(),
        skipped_count: 0,
    };
    let mut seen_roots: HashSet<String> = HashSet::new();
    for root in roots_for(def.id) {
        let root_key = root.to_string_lossy().to_lowercase();
        if !seen_roots.insert(root_key) || !root.is_dir() {
            continue;
        }
        let mut walker = WalkDir::new(&root).follow_links(false);
        if let Some(depth) = def.max_depth {
            walker = walker.max_depth(depth);
        }
        let root_for_filter = root.clone();
        let iter = walker.into_iter().filter_entry(move |entry| {
            // Never descend into symlinks/junctions, and never treat
            // the root itself as a candidate.
            entry.path() == root_for_filter.as_path() || !entry.file_type().is_symlink()
        });
        for entry in iter {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    collected.skipped_count += 1;
                    continue;
                }
            };
            let path = entry.path().to_path_buf();
            if path == root || entry.file_type().is_symlink() {
                continue;
            }
            if entry.file_type().is_dir() {
                collected.dirs.push((root.clone(), path));
                continue;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            match entry.metadata() {
                Ok(metadata) => {
                    if accept_file(def, &path, &metadata) {
                        collected.files.push((root.clone(), path, metadata.len()));
                    }
                }
                Err(_) => collected.skipped_count += 1,
            }
        }
    }
    collected
}

fn recycle_bin_scan() -> (u64, u64, Option<String>) {
    // Size/count via the trash crate's Windows listing. Emptying is
    // deliberately left to Explorer in this version.
    #[cfg(windows)]
    {
        match trash::os_limited::list() {
            Ok(items) => {
                let count = items.len() as u64;
                let mut size: u64 = 0;
                for item in &items {
                    if let Ok(metadata) = trash::os_limited::metadata(item) {
                        // TrashItemSize is Bytes(u64) for files and
                        // Entries(usize) for folders; folder sizes are
                        // not reported, so this is a lower bound.
                        size += metadata.size.size().unwrap_or(0);
                    }
                }
                (size, count, None)
            }
            Err(error) => (0, 0, Some(format!("Could not read the Recycle Bin: {error}"))),
        }
    }
    #[cfg(not(windows))]
    {
        (0, 0, Some("Recycle Bin scan is Windows-only.".to_string()))
    }
}

pub fn scan_junk() -> JunkScanResult {
    let mut categories = Vec::new();
    let mut total: u64 = 0;
    for def in CATEGORY_DEFS {
        let (size_bytes, file_count, skipped_count, unavailable_reason) =
            if def.id == "recycle_bin" {
                let (size, count, reason) = recycle_bin_scan();
                (size, count, 0, reason)
            } else {
                let roots = roots_for(def.id);
                if roots.is_empty() {
                    (
                        0,
                        0,
                        0,
                        Some("Folder not found on this PC.".to_string()),
                    )
                } else {
                    let collected = collect(def);
                    let size: u64 = collected.files.iter().map(|(_, _, s)| *s).sum();
                    (
                        size,
                        collected.files.len() as u64,
                        collected.skipped_count,
                        None,
                    )
                }
            };
        if !def.scan_only {
            total += size_bytes;
        }
        categories.push(JunkCategory {
            id: def.id.to_string(),
            label: def.label.to_string(),
            description: def.description.to_string(),
            safety_note: def.safety_note.to_string(),
            default_selected: def.default_selected,
            review_only: def.review_only,
            scan_only: def.scan_only,
            size_bytes,
            file_count,
            skipped_count,
            available: unavailable_reason.is_none(),
            unavailable_reason,
        });
    }
    JunkScanResult {
        categories,
        total_reclaimable_bytes: total,
    }
}

fn clean_category(def: &CategoryDef) -> CleanCategoryResult {
    let mut result = CleanCategoryResult {
        id: def.id.to_string(),
        label: def.label.to_string(),
        freed_bytes: 0,
        deleted_count: 0,
        skipped_count: 0,
        skipped_bytes: 0,
        message: None,
    };
    if def.scan_only {
        result.message = Some(
            "Scan-only in Findora. Empty the Recycle Bin in Explorer.".to_string(),
        );
        return result;
    }

    let collected = collect(def);
    result.skipped_count += collected.skipped_count;

    // Canonical roots, resolved once, for the containment check.
    let mut canonical_roots: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for (root, _, _) in &collected.files {
        canonical_roots
            .entry(root.clone())
            .or_insert_with(|| root.canonicalize().unwrap_or_else(|_| root.clone()));
    }

    for (root, path, size) in &collected.files {
        // Containment: lexical first, then canonical, so a junction
        // or a swapped path can never escape the allowlisted root.
        let canonical_root = canonical_roots.get(root).cloned().unwrap_or_else(|| root.clone());
        let canonical_file = match path.canonicalize() {
            Ok(p) => p,
            Err(_) => {
                result.skipped_count += 1;
                result.skipped_bytes += size;
                continue;
            }
        };
        if !is_within_root(root, path) || !is_within_root(&canonical_root, &canonical_file) {
            result.skipped_count += 1;
            result.skipped_bytes += size;
            continue;
        }
        // Review-only user files go to the Recycle Bin. Temp/cache
        // deletion is permanent, as the confirm modal states.
        let outcome = if def.review_only {
            trash::delete(path).map_err(|e| e.to_string())
        } else {
            std::fs::remove_file(path).map_err(|e| e.to_string())
        };
        match outcome {
            Ok(()) => {
                result.freed_bytes += size;
                result.deleted_count += 1;
            }
            Err(_) => {
                // Locked or permission-denied: skip honestly.
                result.skipped_count += 1;
                result.skipped_bytes += size;
            }
        }
    }

    if !def.review_only {
        // Remove now-empty subfolders, deepest first. remove_dir
        // only succeeds on empty folders, and the root is excluded.
        let mut dirs = collected.dirs.clone();
        dirs.sort_by_key(|(_, path)| std::cmp::Reverse(path.components().count()));
        for (root, dir) in dirs {
            if is_within_root(&root, &dir) {
                let _ = std::fs::remove_dir(&dir);
            }
        }
    }
    result
}

/// Clean the selected categories. IDs are validated against the
/// allowlist; unknown IDs are refused, never interpreted as paths.
pub fn clean_junk(category_ids: &[String]) -> Result<CleanResult, String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut results = Vec::new();
    let mut total_freed: u64 = 0;
    for id in category_ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        let def = category_def(id)
            .ok_or_else(|| format!("Unknown cleanup category: {id}"))?;
        let result = clean_category(def);
        total_freed += result.freed_bytes;
        results.push(result);
    }
    Ok(CleanResult {
        results,
        total_freed_bytes: total_freed,
    })
}

// ------------------------------------------------------------------
// Duplicates
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile {
    pub path: String,
    pub name: String,
    pub size_bytes: i64,
    pub modified_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub hash: String,
    pub size_bytes: i64,
    pub files: Vec<DuplicateFile>,
    pub reclaimable_bytes: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanResult {
    pub groups: Vec<DuplicateGroup>,
    pub candidates_total: u64,
    pub files_hashed: u64,
    pub bytes_hashed: u64,
    pub capped: bool,
    pub cap_note: Option<String>,
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = blake3::Hasher::new();
    hasher
        .update_reader(file)
        .map_err(|e| e.to_string())?;
    Ok(hasher.finalize().to_string())
}

/// Candidates come from the SQLite index (same size, over 1 MB).
/// Hashing is capped; the cap is reported, never hidden.
pub fn scan_duplicates(
    candidates: Vec<(String, String, i64, i64)>, // path, name, size, modified
) -> DuplicateScanResult {
    let candidates_total = candidates.len() as u64;
    let mut files_hashed: u64 = 0;
    let mut bytes_hashed: u64 = 0;
    let mut capped = false;
    let mut by_key: BTreeMap<(i64, String), Vec<DuplicateFile>> = BTreeMap::new();

    for (path, name, size_bytes, modified_at) in candidates {
        if files_hashed as usize >= DUPLICATE_MAX_FILES_HASHED
            || bytes_hashed + size_bytes.max(0) as u64 > DUPLICATE_MAX_BYTES_HASHED
        {
            capped = true;
            break;
        }
        let Ok(hash) = hash_file(Path::new(&path)) else {
            continue;
        };
        files_hashed += 1;
        bytes_hashed += size_bytes.max(0) as u64;
        by_key
            .entry((size_bytes, hash))
            .or_default()
            .push(DuplicateFile {
                path,
                name,
                size_bytes,
                modified_at,
            });
    }

    let mut groups: Vec<DuplicateGroup> = by_key
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .map(|((size_bytes, hash), files)| {
            let reclaimable = size_bytes * (files.len() as i64 - 1);
            DuplicateGroup {
                hash,
                size_bytes,
                files,
                reclaimable_bytes: reclaimable,
            }
        })
        .collect();
    groups.sort_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes));
    groups.truncate(100);

    DuplicateScanResult {
        groups,
        candidates_total,
        files_hashed,
        bytes_hashed,
        capped,
        cap_note: capped.then(|| {
            format!(
                "Hashing stopped at the safety cap ({DUPLICATE_MAX_FILES_HASHED} files / {} GB). Run it again after clearing some duplicates to continue.",
                DUPLICATE_MAX_BYTES_HASHED / (1024 * 1024 * 1024)
            )
        }),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateTrashGroup {
    pub hash: String,
    pub size_bytes: i64,
    pub all_paths: Vec<String>,
    pub selected_paths: Vec<String>,
}

/// Pure keep-one rule: selection must be a non-empty, duplicate-free
/// subset of the group, and at least one copy must remain.
pub fn validate_keep_one(all_paths: &[String], selected_paths: &[String]) -> Result<(), String> {
    if selected_paths.is_empty() {
        return Err("Nothing selected in this duplicate group.".to_string());
    }
    let all: HashSet<&String> = all_paths.iter().collect();
    let mut seen: HashSet<&String> = HashSet::new();
    for selected in selected_paths {
        if !all.contains(selected) {
            return Err(format!("Selected file is not in the duplicate group: {selected}"));
        }
        if !seen.insert(selected) {
            return Err(format!("File selected twice: {selected}"));
        }
    }
    if selected_paths.len() >= all_paths.len() {
        return Err(
            "At least one copy of each duplicate group must be kept.".to_string(),
        );
    }
    Ok(())
}


// ------------------------------------------------------------------
// Scheduled auto-cleanup (Phase 3)
// ------------------------------------------------------------------

/// Categories a scheduled run may ever touch: allowlisted junk
/// only. Review-only (old installers) and scan-only (Recycle Bin)
/// categories are refused here whatever the settings contain, so a
/// scheduled run can never delete user files. Pure; unit-tested.
pub fn scheduled_categories(requested: &[String]) -> Vec<String> {
    let mut allowed = Vec::new();
    for id in requested {
        if let Some(def) = category_def(id) {
            if !def.review_only && !def.scan_only && !allowed.contains(&def.id.to_string()) {
                allowed.push(def.id.to_string());
            }
        }
    }
    allowed
}

/// Is a scheduled cleanup due? Same weekday, at/after the set local
/// time, and not already run today. Pure; unit-tested.
/// weekday: 0 = Sunday .. 6 = Saturday.
pub fn auto_cleanup_due(
    enabled: bool,
    weekday: u32,
    hour: u32,
    minute: u32,
    now_weekday: u32,
    now_hour: u32,
    now_minute: u32,
    last_run_day: Option<&str>,
    today: &str,
) -> bool {
    if !enabled || weekday != now_weekday {
        return false;
    }
    if last_run_day == Some(today) {
        return false;
    }
    (now_hour, now_minute) >= (hour, minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_root_rejects_root_and_outside() {
        let root = Path::new(r"C:\Users\a\AppData\Local\Temp");
        assert!(is_within_root(root, &root.join("x.tmp")));
        assert!(is_within_root(root, &root.join("sub").join("y.tmp")));
        assert!(!is_within_root(root, root));
        assert!(!is_within_root(root, Path::new(r"C:\Users\a\Documents\keep.docx")));
        assert!(!is_within_root(root, Path::new(r"C:\Users\a\AppData\Local\TempEvil\x")));
    }

    #[test]
    fn unknown_category_is_refused() {
        assert!(clean_junk(&["C:\\Users".to_string()]).is_err());
        assert!(clean_junk(&["not_a_category".to_string()]).is_err());
    }

    #[test]
    fn old_installer_filter() {
        assert!(is_old_installer("exe", OLD_INSTALLER_MIN_AGE_SECS));
        assert!(is_old_installer("MSI", OLD_INSTALLER_MIN_AGE_SECS + 1));
        assert!(!is_old_installer("exe", DAY_SECS));
        assert!(!is_old_installer("docx", OLD_INSTALLER_MIN_AGE_SECS * 2));
    }

    #[test]
    fn keep_one_enforced() {
        let all = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert!(validate_keep_one(&all, &["a".to_string()]).is_ok());
        assert!(validate_keep_one(&all, &["a".to_string(), "b".to_string()]).is_ok());
        assert!(validate_keep_one(&all, &all).is_err());
        assert!(validate_keep_one(&all, &[]).is_err());
        assert!(validate_keep_one(&all, &["z".to_string()]).is_err());
        assert!(validate_keep_one(&all, &["a".to_string(), "a".to_string()]).is_err());
    }

    #[test]
    fn scheduled_cleanup_never_touches_user_files() {
        let requested = vec![
            "user_temp".to_string(),
            "old_installers".to_string(),
            "recycle_bin".to_string(),
            "chrome_cache".to_string(),
            "not_a_category".to_string(),
            "user_temp".to_string(),
        ];
        assert_eq!(
            scheduled_categories(&requested),
            vec!["user_temp".to_string(), "chrome_cache".to_string()]
        );
    }

    #[test]
    fn auto_cleanup_due_logic() {
        // Sunday 10:00 schedule.
        assert!(auto_cleanup_due(true, 0, 10, 0, 0, 10, 5, None, "2026-12-20"));
        assert!(!auto_cleanup_due(true, 0, 10, 0, 0, 9, 59, None, "2026-12-20"));
        assert!(!auto_cleanup_due(true, 0, 10, 0, 1, 11, 0, None, "2026-12-21"));
        assert!(!auto_cleanup_due(false, 0, 10, 0, 0, 11, 0, None, "2026-12-20"));
        assert!(!auto_cleanup_due(
            true, 0, 10, 0, 0, 11, 0, Some("2026-12-20"), "2026-12-20"
        ));
        assert!(auto_cleanup_due(
            true, 0, 10, 0, 0, 11, 0, Some("2026-12-13"), "2026-12-20"
        ));
    }
}
