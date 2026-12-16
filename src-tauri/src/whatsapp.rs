//! WhatsApp media view (Phase 3): find the photos, videos, voice
//! notes and documents WhatsApp Desktop has stored, grouped in one
//! place. Detection checks the known WhatsApp Desktop locations;
//! the user can also point Findora at any folder (for example a
//! phone backup copied to the laptop). Read-only: nothing is moved
//! or deleted here. Grouping uses file metadata from disk, so it
//! works even for folders outside the scan roots.

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::classify::category_for_extension;
use crate::db::FileRecord;

const MAX_WHATSAPP_FILES: usize = 5000;
const MAX_ITEMS_PER_GROUP: usize = 200;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatsAppGroup {
    /// pictures | videos | audio | documents | other
    pub kind: String,
    pub label: String,
    pub count: u64,
    pub total_bytes: i64,
    pub items: Vec<FileRecord>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhatsAppMedia {
    pub found: bool,
    pub root: Option<String>,
    pub total_count: u64,
    pub total_bytes: i64,
    pub groups: Vec<WhatsAppGroup>,
    pub capped: bool,
    pub note: String,
}

/// Known WhatsApp Desktop media locations on Windows, newest app
/// first. Pure path construction; existence checked by caller.
pub fn candidate_locations() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        // Microsoft Store WhatsApp (current).
        let packages = local.join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.contains("whatsapp") {
                    candidates.push(entry.path().join("LocalState"));
                    candidates.push(entry.path().join("LocalCache"));
                }
            }
        }
        candidates.push(local.join("WhatsApp"));
    }
    if let Some(roaming) = dirs::data_dir() {
        // Older Electron WhatsApp Desktop.
        candidates.push(roaming.join("WhatsApp").join("Media"));
        candidates.push(roaming.join("WhatsApp"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("WhatsApp Media"));
        candidates.push(home.join("Documents").join("WhatsApp Media"));
    }
    candidates
}

fn group_label(kind: &str) -> &'static str {
    match kind {
        "pictures" => "Pictures",
        "videos" => "Videos",
        "audio" => "Voice notes & audio",
        "documents" => "Documents",
        _ => "Other files",
    }
}

/// Scan one folder tree into grouped media. Caps are reported.
pub fn scan_whatsapp_folder(root: &Path) -> WhatsAppMedia {
    let mut by_kind: std::collections::BTreeMap<String, Vec<FileRecord>> =
        std::collections::BTreeMap::new();
    let mut total_count: u64 = 0;
    let mut total_bytes: i64 = 0;
    let mut capped = false;

    let walker = walkdir::WalkDir::new(root).follow_links(false);
    for entry in walker.into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        if total_count as usize >= MAX_WHATSAPP_FILES {
            capped = true;
            break;
        }
        let Some(record) = crate::scan::scanned_file_for(entry.path()) else {
            continue;
        };
        // Skip WhatsApp's own databases/logs; media and documents
        // are the point of this view.
        let name_lower = record.name.to_lowercase();
        if name_lower.ends_with(".db")
            || name_lower.ends_with(".sqlite")
            || name_lower.ends_with(".log")
            || name_lower == "msgstore.db.crypt14"
        {
            continue;
        }
        total_count += 1;
        total_bytes += record.size_bytes;
        by_kind
            .entry(record.category.clone())
            .or_default()
            .push(FileRecord {
                id: 0,
                path: record.path,
                name: record.name,
                folder: record.folder,
                extension: record.extension,
                category: record.category,
                size_bytes: record.size_bytes,
                modified_at: record.modified_at,
                created_at: record.created_at,
                favourite: false,
                tags: Vec::new(),
                note: None,
                content_snippet: None,
                matched_in_content: false,
            });
    }

    let order = ["pictures", "videos", "audio", "documents", "other"];
    let mut groups = Vec::new();
    for kind in order {
        if let Some(mut items) = by_kind.remove(kind) {
            items.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
            let count = items.len() as u64;
            let bytes: i64 = items.iter().map(|i| i.size_bytes).sum();
            items.truncate(MAX_ITEMS_PER_GROUP);
            groups.push(WhatsAppGroup {
                kind: kind.to_string(),
                label: group_label(kind).to_string(),
                count,
                total_bytes: bytes,
                items,
            });
        }
    }
    // Anything left (archives/installers) folds into Other.
    let mut other_items: Vec<FileRecord> = by_kind.into_values().flatten().collect();
    if !other_items.is_empty() {
        other_items.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
        let count = other_items.len() as u64;
        let bytes: i64 = other_items.iter().map(|i| i.size_bytes).sum();
        other_items.truncate(MAX_ITEMS_PER_GROUP);
        groups.push(WhatsAppGroup {
            kind: "other".to_string(),
            label: group_label("other").to_string(),
            count,
            total_bytes: bytes,
            items: other_items,
        });
    }

    WhatsAppMedia {
        found: true,
        root: Some(root.to_string_lossy().to_string()),
        total_count,
        total_bytes,
        groups,
        capped,
        note: if capped {
            format!(
                "Showing the first {MAX_WHATSAPP_FILES} files found. Pick a narrower folder to see the rest."
            )
        } else {
            "Read-only view. Files stay exactly where WhatsApp put them.".to_string()
        },
    }
}

/// Resolve the WhatsApp media folder: user-picked first, then
/// auto-detection. Honest empty state when nothing is found.
pub fn whatsapp_media(picked_folder: Option<&str>) -> WhatsAppMedia {
    if let Some(folder) = picked_folder {
        let path = PathBuf::from(folder.trim());
        if path.is_dir() {
            return scan_whatsapp_folder(&path);
        }
        return WhatsAppMedia {
            found: false,
            root: Some(folder.to_string()),
            total_count: 0,
            total_bytes: 0,
            groups: Vec::new(),
            capped: false,
            note: format!(
                "The folder you picked does not exist: {folder}. Pick another folder, or clear it to auto-detect."
            ),
        };
    }
    for candidate in candidate_locations() {
        if candidate.is_dir() {
            let media = scan_whatsapp_folder(&candidate);
            if media.total_count > 0 {
                return media;
            }
        }
    }
    WhatsAppMedia {
        found: false,
        root: None,
        total_count: 0,
        total_bytes: 0,
        groups: Vec::new(),
        capped: false,
        note: "No WhatsApp Desktop media folder was found on this laptop. If you copied WhatsApp media from your phone, pick that folder below.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_labels() {
        assert_eq!(group_label("audio"), "Voice notes & audio");
        assert_eq!(category_for_extension("opus"), "audio");
        assert_eq!(category_for_extension("mp4"), "videos");
    }
}
