//! File category classification by extension. Single source of truth,
//! mirrored only as labels in the frontend.

pub const CATEGORIES: [&str; 7] = [
    "videos",
    "documents",
    "pictures",
    "audio",
    "archives",
    "installers",
    "other",
];

pub fn category_for_extension(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
        | "3gp" | "mts" => "videos", // .ts is TypeScript far more often than MPEG-TS here
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt"
        | "ods" | "odp" | "csv" | "md" | "epub" => "documents",
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "heif"
        | "svg" | "ico" | "raw" | "cr2" | "nef" | "arw" | "dng" => "pictures",
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "img" => "archives",
        "exe" | "msi" | "msix" | "appx" | "dmg" | "pkg" | "deb" | "rpm" => "installers",
        _ => "other",
    }
}

/// Normalises a user-facing type filter (`type:video`) to a category.
pub fn category_for_type_filter(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "video" | "videos" | "movie" | "movies" => Some("videos"),
        "document" | "documents" | "doc" | "docs" => Some("documents"),
        "picture" | "pictures" | "image" | "images" | "photo" | "photos" => Some("pictures"),
        "audio" | "music" | "sound" => Some("audio"),
        "archive" | "archives" | "zip" => Some("archives"),
        "installer" | "installers" | "setup" => Some("installers"),
        "other" => Some("other"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_extensions_case_insensitively() {
        assert_eq!(category_for_extension("MP4"), "videos");
        assert_eq!(category_for_extension("pdf"), "documents");
        assert_eq!(category_for_extension("Jpeg"), "pictures");
        assert_eq!(category_for_extension("m4a"), "audio");
        assert_eq!(category_for_extension("zip"), "archives");
        assert_eq!(category_for_extension("msi"), "installers");
        assert_eq!(category_for_extension("ts"), "other");
    }

    #[test]
    fn unknown_and_empty_extensions_are_other() {
        assert_eq!(category_for_extension("xyz"), "other");
        assert_eq!(category_for_extension(""), "other");
    }

    #[test]
    fn type_filter_aliases() {
        assert_eq!(category_for_type_filter("video"), Some("videos"));
        assert_eq!(category_for_type_filter("Photos"), Some("pictures"));
        assert_eq!(category_for_type_filter("banana"), None);
    }
}
