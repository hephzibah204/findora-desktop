//! Batch rename and organise-into-folders (Phase 3).
//!
//! Safety model: only indexed files, never system paths. Every
//! operation is previewed first, collisions block a rename batch,
//! organise naming is collision-safe, and both write a manifest in
//! app data so the last batch can be undone. The index (and tags,
//! favourites, notes keyed by path) follows the file.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::db;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreviewItem {
    pub old_path: String,
    pub old_name: String,
    pub new_name: String,
    pub new_path: String,
    pub collision: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveResult {
    pub moved_count: u64,
    pub failures: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganisePreviewItem {
    pub old_path: String,
    pub name: String,
    pub new_path: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Manifest {
    kind: String,
    at: i64,
    moves: Vec<ManifestMove>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManifestMove {
    from: String,
    to: String,
}

const SYSTEM_COMPONENTS: [&str; 6] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "system volume information",
    "$recycle.bin",
];

/// Refuse to rename/move anything under a system location, even if
/// it somehow got indexed. Pure; unit-tested.
pub fn is_system_path(path: &Path) -> bool {
    path.components().any(|component| {
        SYSTEM_COMPONENTS
            .contains(&component.as_os_str().to_string_lossy().to_lowercase().as_str())
    })
}

/// Make a file name safe for Windows: strip illegal characters and
/// trailing dots/spaces, refuse reserved device names. Pure.
pub fn sanitize_file_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32 {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        return None;
    }
    let stem = trimmed
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(&trimmed)
        .to_uppercase();
    if [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
        "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&stem.as_str())
    {
        return None;
    }
    Some(trimmed)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil-from-days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn date_parts(unix_secs: i64) -> (i64, u32, u32) {
    civil_from_days(unix_secs.div_euclid(86_400))
}

/// Apply a rename pattern to one file. Tokens: {name} stem,
/// {ext} extension without dot, {n} sequence number, {nn} padded,
/// {date} modified YYYY-MM-DD, {folder} parent folder name.
/// Find/replace runs on the stem first. Pure; unit-tested.
pub fn apply_rename_pattern(
    pattern: &str,
    find: &str,
    replace: &str,
    old_name: &str,
    folder_name: &str,
    modified_at: i64,
    index: usize,
) -> Option<String> {
    let (stem, extension) = match old_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), ext.to_string()),
        _ => (old_name.to_string(), String::new()),
    };
    let stem = if find.is_empty() {
        stem
    } else {
        stem.replace(find, replace)
    };
    let (year, month, day) = date_parts(modified_at);
    let mut result = pattern.to_string();
    result = result.replace("{name}", &stem);
    result = result.replace("{ext}", &extension);
    result = result.replace("{nn}", &format!("{:02}", index + 1));
    result = result.replace("{n}", &(index + 1).to_string());
    result = result.replace("{date}", &format!("{year:04}-{month:02}-{day:02}"));
    result = result.replace("{folder}", folder_name);
    // If the pattern did not place the extension, keep the original.
    let has_ext_token = pattern.contains("{ext}");
    let final_name = if has_ext_token || extension.is_empty() {
        result
    } else if result.to_lowercase().ends_with(&format!(".{}", extension.to_lowercase())) {
        result
    } else {
        format!("{result}.{extension}")
    };
    sanitize_file_name(&final_name)
}

/// Build the rename preview, flagging collisions: duplicate targets
/// inside the batch, or a target that already exists on disk and is
/// not itself being renamed away. `exists` is injected for tests.
pub fn rename_preview<F>(
    files: &[(String, String, String, i64)], // path, name, folder, modified
    pattern: &str,
    find: &str,
    replace: &str,
    exists: F,
) -> Vec<RenamePreviewItem>
where
    F: Fn(&Path) -> bool,
{
    let sources: HashSet<String> = files
        .iter()
        .map(|(path, _, _, _)| path.to_lowercase())
        .collect();
    let mut planned: Vec<RenamePreviewItem> = Vec::new();
    for (index, (path, name, folder, modified_at)) in files.iter().enumerate() {
        let folder_name = Path::new(folder)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        match apply_rename_pattern(pattern, find, replace, name, &folder_name, *modified_at, index)
        {
            Some(new_name) => {
                let new_path = Path::new(folder).join(&new_name);
                planned.push(RenamePreviewItem {
                    old_path: path.clone(),
                    old_name: name.clone(),
                    new_name,
                    new_path: new_path.to_string_lossy().to_string(),
                    collision: false,
                    error: None,
                });
            }
            None => planned.push(RenamePreviewItem {
                old_path: path.clone(),
                old_name: name.clone(),
                new_name: String::new(),
                new_path: String::new(),
                collision: true,
                error: Some("Pattern produces an empty or reserved file name.".to_string()),
            }),
        }
    }
    // Collision pass.
    let mut target_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for item in &planned {
        if !item.new_path.is_empty() {
            *target_counts
                .entry(item.new_path.to_lowercase())
                .or_insert(0) += 1;
        }
    }
    for item in &mut planned {
        if item.new_path.is_empty() {
            continue;
        }
        let target_lower = item.new_path.to_lowercase();
        let unchanged = target_lower == item.old_path.to_lowercase();
        if target_counts.get(&target_lower).copied().unwrap_or(0) > 1 && !unchanged {
            item.collision = true;
            item.error = Some("Two files in this batch would get this name.".to_string());
        } else if !unchanged
            && !sources.contains(&target_lower)
            && exists(Path::new(&item.new_path))
        {
            item.collision = true;
            item.error = Some("A file with this name already exists here.".to_string());
        }
    }
    planned
}

fn manifest_path(app_data_dir: &Path, kind: &str) -> PathBuf {
    app_data_dir.join(format!("{kind}-manifest.json"))
}

fn write_manifest(app_data_dir: &Path, kind: &str, moves: Vec<ManifestMove>) -> Result<(), String> {
    std::fs::create_dir_all(app_data_dir).map_err(|e| e.to_string())?;
    let manifest = Manifest {
        kind: kind.to_string(),
        at: db::now_secs(),
        moves,
    };
    let raw = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(manifest_path(app_data_dir, kind), raw).map_err(|e| e.to_string())
}

fn read_manifest(app_data_dir: &Path, kind: &str) -> Result<Manifest, String> {
    let raw = std::fs::read_to_string(manifest_path(app_data_dir, kind))
        .map_err(|_| format!("No {kind} batch to undo."))?;
    serde_json::from_str(&raw).map_err(|e| format!("Undo manifest is unreadable: {e}"))
}

/// Move a file, falling back to copy+verify+delete across drives.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            let copied = std::fs::copy(from, to).map_err(|e| e.to_string())?;
            let source_size = std::fs::metadata(from).map(|m| m.len()).unwrap_or(0);
            if copied != source_size {
                let _ = std::fs::remove_file(to);
                return Err("Copy verification failed; original left in place.".to_string());
            }
            std::fs::remove_file(from).map_err(|e| e.to_string())
        }
    }
}

fn indexed_file_rows(
    conn: &rusqlite::Connection,
    paths: &[String],
) -> Result<Vec<(String, String, String, String, i64)>, String> {
    // (path, name, folder, category, modified_at)
    let mut rows = Vec::new();
    for path in paths {
        let row = conn
            .query_row(
                "SELECT path, name, folder, category, modified_at FROM files WHERE path = ?1",
                rusqlite::params![path],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .map_err(|_| format!("Not in the Findora index: {path}"))?;
        if is_system_path(Path::new(path)) {
            return Err(format!(
                "Refusing to move a file in a system location: {path}"
            ));
        }
        rows.push(row);
    }
    Ok(rows)
}

pub fn preview_rename(
    conn: &rusqlite::Connection,
    paths: &[String],
    pattern: &str,
    find: &str,
    replace: &str,
) -> Result<Vec<RenamePreviewItem>, String> {
    if paths.is_empty() {
        return Err("Select at least one file to rename.".to_string());
    }
    if pattern.trim().is_empty() && find.is_empty() {
        return Err("Enter a rename pattern or a find/replace pair.".to_string());
    }
    let rows = indexed_file_rows(conn, paths)?;
    let files: Vec<(String, String, String, i64)> = rows
        .into_iter()
        .map(|(path, name, folder, _category, modified)| (path, name, folder, modified))
        .collect();
    let effective_pattern = if pattern.trim().is_empty() {
        "{name}"
    } else {
        pattern
    };
    Ok(rename_preview(
        &files,
        effective_pattern,
        find,
        replace,
        |path| path.exists(),
    ))
}

pub fn apply_rename(
    conn: &rusqlite::Connection,
    app_data_dir: &Path,
    paths: &[String],
    pattern: &str,
    find: &str,
    replace: &str,
) -> Result<MoveResult, String> {
    let preview = preview_rename(conn, paths, pattern, find, replace)?;
    if preview.iter().any(|item| item.collision) {
        return Err(
            "Rename blocked: resolve the collisions shown in the preview first.".to_string(),
        );
    }
    // Two-phase rename via temporary names so swaps and chains in
    // one batch cannot clobber each other.
    let stamp = db::now_secs();
    let mut staged: Vec<(String, String, String)> = Vec::new(); // old, temp, new
    let mut failures = Vec::new();
    for (index, item) in preview.iter().enumerate() {
        if item.old_path.eq_ignore_ascii_case(&item.new_path) {
            continue;
        }
        let temp = Path::new(&item.old_path)
            .with_file_name(format!(".findora-rename-{stamp}-{index}.tmp"));
        match std::fs::rename(&item.old_path, &temp) {
            Ok(()) => staged.push((
                item.old_path.clone(),
                temp.to_string_lossy().to_string(),
                item.new_path.clone(),
            )),
            Err(error) => failures.push(format!("Could not rename {}: {error}", item.old_name)),
        }
    }
    let mut moves = Vec::new();
    for (old, temp, new) in staged {
        match std::fs::rename(&temp, &new) {
            Ok(()) => {
                let _ = db::rename_index_path(conn, &old, &new);
                moves.push(ManifestMove { from: old, to: new });
            }
            Err(error) => {
                // Roll this one back to its original name.
                let _ = std::fs::rename(&temp, &old);
                failures.push(format!("Could not finish renaming {old}: {error}"));
            }
        }
    }
    let moved = moves.len() as u64;
    if !moves.is_empty() {
        write_manifest(app_data_dir, "rename", moves)?;
    }
    Ok(MoveResult {
        moved_count: moved,
        failures,
        message: format!("Renamed {moved} file(s). Undo is available for this batch."),
    })
}

/// Category folder names for organise. Pure.
pub fn organise_category_folder(category: &str) -> &'static str {
    match category {
        "videos" => "Videos",
        "documents" => "Documents",
        "pictures" => "Pictures",
        "audio" => "Audio",
        "archives" => "Archives",
        "installers" => "Installers",
        _ => "Other",
    }
}

/// Collision-safe target name: name.ext, name (2).ext, ... given a
/// set of taken lowercase paths. Pure; unit-tested.
pub fn collision_safe_path(
    folder: &Path,
    file_name: &str,
    taken: &HashSet<String>,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let candidate = folder.join(file_name);
    if !taken.contains(&candidate.to_string_lossy().to_lowercase()) && !exists(&candidate) {
        return candidate;
    }
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), Some(ext.to_string())),
        _ => (file_name.to_string(), None),
    };
    for n in 2..10_000 {
        let name = match &extension {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = folder.join(name);
        if !taken.contains(&candidate.to_string_lossy().to_lowercase()) && !exists(&candidate) {
            return candidate;
        }
    }
    folder.join(file_name)
}

/// Organise plan: target/<Category>/<YYYY>/<MM>/<name>, with
/// collision-safe naming against disk and within the plan.
pub fn organise_plan<F>(
    files: &[(String, String, String, i64)], // path, name, category, modified
    target: &Path,
    exists: F,
) -> Vec<OrganisePreviewItem>
where
    F: Fn(&Path) -> bool,
{
    let mut taken: HashSet<String> = HashSet::new();
    let mut plan = Vec::new();
    for (path, name, category, modified_at) in files {
        let (year, month, _day) = date_parts(*modified_at);
        let folder = target
            .join(organise_category_folder(category))
            .join(format!("{year:04}"))
            .join(format!("{month:02}"));
        // A file already exactly where the plan would put it stays.
        let direct = folder.join(name);
        let new_path = if direct.to_string_lossy().eq_ignore_ascii_case(path) {
            direct
        } else {
            collision_safe_path(&folder, name, &taken, &exists)
        };
        taken.insert(new_path.to_string_lossy().to_lowercase());
        plan.push(OrganisePreviewItem {
            old_path: path.clone(),
            name: name.clone(),
            new_path: new_path.to_string_lossy().to_string(),
            category: category.clone(),
        });
    }
    plan
}

pub fn preview_organise(
    conn: &rusqlite::Connection,
    paths: &[String],
    target: &str,
) -> Result<Vec<OrganisePreviewItem>, String> {
    if paths.is_empty() {
        return Err("Select at least one file to organise.".to_string());
    }
    let target = target.trim();
    if target.is_empty() {
        return Err("Choose a target folder.".to_string());
    }
    if is_system_path(Path::new(target)) {
        return Err("Refusing to organise into a system location.".to_string());
    }
    let rows = indexed_file_rows(conn, paths)?;
    let files: Vec<(String, String, String, i64)> = rows
        .into_iter()
        .map(|(path, name, _folder, category, modified)| (path, name, category, modified))
        .collect();
    Ok(organise_plan(&files, Path::new(target), |path| {
        path.exists()
    }))
}

pub fn apply_organise(
    conn: &rusqlite::Connection,
    app_data_dir: &Path,
    paths: &[String],
    target: &str,
) -> Result<MoveResult, String> {
    let plan = preview_organise(conn, paths, target)?;
    let mut moves = Vec::new();
    let mut failures = Vec::new();
    for item in &plan {
        if item.old_path.eq_ignore_ascii_case(&item.new_path) {
            continue;
        }
        match move_file(Path::new(&item.old_path), Path::new(&item.new_path)) {
            Ok(()) => {
                let _ = db::rename_index_path(conn, &item.old_path, &item.new_path);
                moves.push(ManifestMove {
                    from: item.old_path.clone(),
                    to: item.new_path.clone(),
                });
            }
            Err(error) => failures.push(format!("Could not move {}: {error}", item.name)),
        }
    }
    let moved = moves.len() as u64;
    if !moves.is_empty() {
        write_manifest(app_data_dir, "organise", moves)?;
    }
    Ok(MoveResult {
        moved_count: moved,
        failures,
        message: format!(
            "Organised {moved} file(s) into {target}. Undo is available for this batch."
        ),
    })
}

/// Undo the last batch of the given kind ("rename" | "organise").
/// Files that moved again since, or whose original spot is taken,
/// are reported and left alone.
pub fn undo_batch(
    conn: &rusqlite::Connection,
    app_data_dir: &Path,
    kind: &str,
) -> Result<MoveResult, String> {
    let manifest = read_manifest(app_data_dir, kind)?;
    let mut restored = 0u64;
    let mut failures = Vec::new();
    for mv in manifest.moves.iter().rev() {
        if !Path::new(&mv.to).exists() {
            failures.push(format!("No longer at the moved location: {}", mv.to));
            continue;
        }
        if Path::new(&mv.from).exists() {
            failures.push(format!(
                "Original location is occupied again, left alone: {}",
                mv.from
            ));
            continue;
        }
        match move_file(Path::new(&mv.to), Path::new(&mv.from)) {
            Ok(()) => {
                let _ = db::rename_index_path(conn, &mv.to, &mv.from);
                restored += 1;
            }
            Err(error) => failures.push(format!("Could not restore {}: {error}", mv.from)),
        }
    }
    if failures.is_empty() {
        let _ = std::fs::remove_file(manifest_path(app_data_dir, kind));
    }
    Ok(MoveResult {
        moved_count: restored,
        failures,
        message: format!("Restored {restored} file(s) to their previous locations."),
    })
}

pub fn default_organise_target() -> String {
    dirs::document_dir()
        .map(|docs| docs.join("Organised").to_string_lossy().to_string())
        .unwrap_or_else(|| r"C:\Users\Public\Documents\Organised".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_pattern_tokens() {
        // 2026-12-16T00:00:00Z
        let modified = 1_797_379_200;
        assert_eq!(
            apply_rename_pattern(
                "{date}-{name}-{nn}",
                "",
                "",
                "receipt.pdf",
                "Downloads",
                modified,
                0
            )
            .as_deref(),
            Some("2026-12-16-receipt-01.pdf")
        );
        assert_eq!(
            apply_rename_pattern("{folder}-{n}", "IMG", "Photo", "IMG_1.jpg", "Camera", modified, 4)
                .as_deref(),
            Some("Camera-5.jpg")
        );
        assert_eq!(
            apply_rename_pattern("{name}", "", "", "CON.txt", "Docs", modified, 0),
            None
        );
    }

    #[test]
    fn rename_collisions_flagged() {
        let files = vec![
            (r"C:\Docs\a.txt".to_string(), "a.txt".to_string(), r"C:\Docs".to_string(), 0),
            (r"C:\Docs\b.txt".to_string(), "b.txt".to_string(), r"C:\Docs".to_string(), 0),
        ];
        let preview = rename_preview(&files, "same", "", "", |_| false);
        assert!(preview.iter().all(|item| item.collision));
        let preview = rename_preview(&files, "{name}-{n}", "", "", |path| {
            path.to_string_lossy().ends_with("a-1.txt")
        });
        assert!(preview[0].collision);
        assert!(!preview[1].collision);
    }

    #[test]
    #[cfg(windows)]
    fn organise_plan_layout_and_collision_names() {
        let files = vec![
            (
                r"C:\Downloads\lesson.mp4".to_string(),
                "lesson.mp4".to_string(),
                "videos".to_string(),
                1_797_379_200,
            ),
            (
                r"C:\Desktop\lesson.mp4".to_string(),
                "lesson.mp4".to_string(),
                "videos".to_string(),
                1_797_379_200,
            ),
        ];
        let plan = organise_plan(&files, Path::new(r"C:\Users\a\Documents\Organised"), |_| false);
        assert_eq!(
            plan[0].new_path,
            r"C:\Users\a\Documents\Organised\Videos\2026\12\lesson.mp4"
        );
        assert_eq!(
            plan[1].new_path,
            r"C:\Users\a\Documents\Organised\Videos\2026\12\lesson (2).mp4"
        );
    }

    #[test]
    #[cfg(windows)]
    fn system_paths_refused() {
        assert!(is_system_path(Path::new(r"C:\Windows\System32\x.dll")));
        assert!(is_system_path(Path::new(r"C:\Program Files\App\app.exe")));
        assert!(!is_system_path(Path::new(r"C:\Users\a\Documents\keep.docx")));
    }

    #[test]
    fn sanitize_names() {
        assert_eq!(sanitize_file_name("a/b:c?.txt").as_deref(), Some("a-b-c-.txt"));
        assert_eq!(sanitize_file_name("  name.  ").as_deref(), Some("name"));
        assert_eq!(sanitize_file_name("NUL"), None);
        assert_eq!(sanitize_file_name("   "), None);
    }
}
