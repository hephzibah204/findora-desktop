//! Local content extraction for content search (Phase 2).
//!
//! Text is extracted on the laptop from PDF, Office Open XML
//! (DOCX/XLSX/PPTX are zip + XML), and plain-text/code files, then
//! stored in the local SQLite FTS index. Nothing leaves the machine.
//! Caps keep one huge or hostile file from stalling indexing:
//! files over 25 MB are skipped, stored text is capped, encrypted
//! or corrupt files are skipped and counted, never forced.

use serde::Serialize;
use std::io::Read;
use std::path::Path;

use crate::db;

pub const CONTENT_MAX_FILE_BYTES: i64 = 25 * 1024 * 1024;
pub const CONTENT_MAX_TEXT_CHARS: usize = 200_000;
const TEXT_READ_CAP_BYTES: u64 = 1024 * 1024;
const XML_ENTRY_CAP_BYTES: u64 = 8 * 1024 * 1024;
const PDF_MAX_PAGES: usize = 300;

pub const CONTENT_EXTENSIONS: [&str; 34] = [
    "pdf", "docx", "xlsx", "pptx", "txt", "md", "markdown", "csv", "log", "rtf", "json",
    "xml", "html", "htm", "rs", "ts", "tsx", "js", "jsx", "py", "php", "java", "c", "h",
    "cpp", "cs", "go", "rb", "sql", "sh", "ps1", "bat", "toml", "yaml",
];

pub fn is_content_indexable(extension: &str) -> bool {
    CONTENT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentProgress {
    /// indexing | done | error
    pub phase: String,
    pub processed: i64,
    pub total: i64,
    pub skipped: i64,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentStatus {
    pub indexing: bool,
    pub enabled: bool,
    pub indexed_count: i64,
    pub pending_count: i64,
    pub message: Option<String>,
}

/// Collapse whitespace runs and cap stored length on a char
/// boundary. Pure; unit-tested.
pub fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(CONTENT_MAX_TEXT_CHARS));
    let mut last_was_space = true; // also trims leading space
    for ch in raw.chars() {
        if out.chars().count() >= CONTENT_MAX_TEXT_CHARS {
            break;
        }
        if ch == '\0' {
            continue;
        }
        if ch.is_whitespace() {
            if !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        } else {
            out.push(ch);
            last_was_space = false;
        }
    }
    out.trim_end().to_string()
}

/// Decode the XML entities Office parts actually use. Pure.
pub fn unescape_xml(raw: &str) -> String {
    raw.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#xA;", "\n")
        .replace("&#10;", "\n")
        .replace("&#x9;", "\t")
        .replace("&#9;", "\t")
        .replace("&amp;", "&")
}

/// Extract visible text from an XML part: paragraph/row breaks
/// become newlines, every other tag is dropped. Pure; unit-tested.
/// This is deliberately not a full XML parser: Office text lives in
/// <w:t>/<a:t>/<t> runs and tag-stripping recovers it faithfully
/// enough for search, without another dependency.
pub fn xml_to_text(xml: &str) -> String {
    let mut spaced = String::with_capacity(xml.len());
    let mut rest = xml;
    // Structural breaks become newlines in the scan below.
    while let Some(open) = rest.find('<') {
        spaced.push_str(&rest[..open]);
        let Some(close_rel) = rest[open..].find('>') else {
            break;
        };
        let tag = &rest[open..open + close_rel + 1];
        let tag_name = tag
            .trim_start_matches('<')
            .trim_start_matches('/')
            .split([' ', '/', '>'])
            .next()
            .unwrap_or("");
        let is_break = (tag.starts_with("</")
            && matches!(tag_name, "w:p" | "a:p" | "row" | "si" | "w:tr" | "a:tr"))
            || matches!(tag_name, "w:br" | "a:br" | "w:tab");
        if is_break {
            spaced.push('\n');
        } else if tag.starts_with("</") {
            spaced.push(' ');
        }
        rest = &rest[open + close_rel + 1..];
    }
    spaced.push_str(rest);
    unescape_xml(&spaced)
}

fn read_capped(reader: impl Read, cap: u64) -> Option<String> {
    let mut bytes = Vec::new();
    reader.take(cap).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).to_string())
}

fn extract_zip_parts(path: &Path, wanted: impl Fn(&str) -> bool) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    let mut combined = String::new();
    for index in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(index) else {
            continue;
        };
        // zip 2.x: entry.name() is &str. Encrypted entries error on
        // read and are skipped honestly below.
        let name = entry.name().to_string();
        if !wanted(&name) {
            continue;
        }
        if entry.size() > XML_ENTRY_CAP_BYTES * 4 {
            continue;
        }
        if let Some(xml) = read_capped(&mut entry, XML_ENTRY_CAP_BYTES) {
            combined.push_str(&xml_to_text(&xml));
            combined.push('\n');
            if combined.chars().count() >= CONTENT_MAX_TEXT_CHARS {
                break;
            }
        }
    }
    if combined.trim().is_empty() {
        None
    } else {
        Some(combined)
    }
}

fn extract_pdf(path: &Path) -> Option<String> {
    // lopdf auto-decrypts empty-password PDFs; password-protected
    // or corrupt files error here and are skipped.
    let doc = lopdf::Document::load(path).ok()?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return None;
    }
    let page_numbers: Vec<u32> = pages.keys().take(PDF_MAX_PAGES).cloned().collect();
    let text = doc.extract_text(&page_numbers).ok()?;
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Extract searchable text from one file. None means skipped
/// (unsupported, too big, encrypted, corrupt, or no text layer).
pub fn extract_text(path: &Path, extension: &str, size_bytes: i64) -> Option<String> {
    if size_bytes > CONTENT_MAX_FILE_BYTES || !is_content_indexable(extension) {
        return None;
    }
    let ext = extension.to_ascii_lowercase();
    let raw = match ext.as_str() {
        "pdf" => extract_pdf(path)?,
        "docx" => extract_zip_parts(path, |name| {
            name == "word/document.xml"
                || (name.starts_with("word/header") && name.ends_with(".xml"))
                || (name.starts_with("word/footer") && name.ends_with(".xml"))
        })?,
        "xlsx" => extract_zip_parts(path, |name| {
            name == "xl/sharedStrings.xml"
                || (name.starts_with("xl/worksheets/") && name.ends_with(".xml"))
        })?,
        "pptx" => extract_zip_parts(path, |name| {
            name.starts_with("ppt/slides/slide") && name.ends_with(".xml")
        })?,
        "rtf" => {
            let file = std::fs::File::open(path).ok()?;
            let text = read_capped(file, TEXT_READ_CAP_BYTES)?;
            // Crude RTF strip: drop control words and groups braces.
            let mut out = String::new();
            let mut chars = text.chars().peekable();
            while let Some(ch) = chars.next() {
                match ch {
                    '\\' => {
                        while matches!(chars.peek(), Some(c) if c.is_ascii_alphanumeric() || *c == '-') {
                            chars.next();
                        }
                        if matches!(chars.peek(), Some(' ')) {
                            chars.next();
                        }
                        out.push(' ');
                    }
                    '{' | '}' => out.push(' '),
                    _ => out.push(ch),
                }
            }
            out
        }
        _ => {
            let file = std::fs::File::open(path).ok()?;
            read_capped(file, TEXT_READ_CAP_BYTES)?
        }
    };
    let normalized = normalize_text(&raw);
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// Short snippet around the first term found in the text.
/// Pure; unit-tested. Case-insensitive, word-boundary tolerant
/// (prefix matches count, mirroring the FTS prefix search).
pub fn make_snippet(text: &str, terms: &[String]) -> Option<String> {
    let lower = text.to_lowercase();
    let mut best: Option<(usize, usize)> = None; // (byte index, term len)
    for term in terms {
        let needle = term.to_lowercase();
        if needle.is_empty() {
            continue;
        }
        if let Some(at) = lower.find(&needle) {
            if best.map(|(b, _)| at < b).unwrap_or(true) {
                best = Some((at, needle.len()));
            }
        }
    }
    let (at, term_len) = best?;
    // Expand to char boundaries around the match.
    let mut start = at.saturating_sub(70);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (at + term_len + 90).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let mut snippet = String::new();
    if start > 0 {
        snippet.push_str("... ");
    }
    snippet.push_str(text[start..end].trim());
    if end < text.len() {
        snippet.push_str(" ...");
    }
    Some(snippet)
}

/// Index (or refresh) extracted text for every candidate file.
/// Runs on a background thread; name search stays available because
/// this uses its own connection and WAL. Files that yield no text
/// get an empty row stamped with the source version, so they are
/// not retried until the file changes.
pub fn run_content_index<F>(db_path: &Path, mut on_progress: F) -> Result<ContentProgress, String>
where
    F: FnMut(ContentProgress),
{
    let conn = db::open_database(db_path)?;
    let candidates = db::content_candidates(&conn, &CONTENT_EXTENSIONS, CONTENT_MAX_FILE_BYTES)?;
    let total = candidates.len() as i64;
    if total == 0 {
        let done = ContentProgress {
            phase: "done".to_string(),
            processed: 0,
            total: 0,
            skipped: 0,
            message: Some("Document text is already indexed.".to_string()),
        };
        on_progress(done.clone());
        return Ok(done);
    }
    on_progress(ContentProgress {
        phase: "indexing".to_string(),
        processed: 0,
        total,
        skipped: 0,
        message: None,
    });

    // Extract in parallel, write on this thread.
    use rayon::prelude::*;
    let extracted: Vec<(i64, i64, i64, Option<String>)> = candidates
        .par_iter()
        .map(|(id, path, extension, size_bytes, modified_at)| {
            let text = extract_text(Path::new(path), extension, *size_bytes);
            (*id, *modified_at, *size_bytes, text)
        })
        .collect();

    let mut processed: i64 = 0;
    let mut skipped: i64 = 0;
    for (id, modified_at, size_bytes, text) in extracted {
        match &text {
            Some(text) => {
                let _ = db::upsert_content(&conn, id, text, modified_at, size_bytes);
            }
            None => {
                skipped += 1;
                let _ = db::upsert_content(&conn, id, "", modified_at, size_bytes);
            }
        }
        processed += 1;
        if processed % 50 == 0 || processed == total {
            on_progress(ContentProgress {
                phase: "indexing".to_string(),
                processed,
                total,
                skipped,
                message: None,
            });
        }
    }

    let done = ContentProgress {
        phase: "done".to_string(),
        processed,
        total,
        skipped,
        message: Some(format!(
            "Indexed text from {} documents. {} skipped (encrypted, corrupt, scanned images with no text layer, or over the size cap).",
            processed - skipped,
            skipped
        )),
    };
    on_progress(done.clone());
    Ok(done)
}

/// Refresh one file's extracted text (watcher path).
pub fn index_one_file(conn: &rusqlite::Connection, path: &str) {
    let Ok((id, extension, size_bytes, modified_at)) = conn.query_row(
        "SELECT id, extension, size_bytes, modified_at FROM files WHERE path = ?1",
        rusqlite::params![path],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        },
    ) else {
        return;
    };
    if !is_content_indexable(&extension) {
        return;
    }
    let text = extract_text(Path::new(path), &extension, size_bytes).unwrap_or_default();
    let _ = db::upsert_content(conn, id, &text, modified_at, size_bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_text_extraction_keeps_runs_and_breaks() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>School fees</w:t></w:r><w:r><w:t>receipt &amp; balance</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:body></w:document>"#;
        let text = normalize_text(&xml_to_text(xml));
        assert_eq!(text, "School fees receipt & balance Second line");
    }

    #[test]
    fn xlsx_shared_strings_extract() {
        let xml = "<sst><si><t>Lead</t></si><si><t>Generated &lt;2026&gt;</t></si></sst>";
        let text = normalize_text(&xml_to_text(xml));
        assert_eq!(text, "Lead Generated <2026>");
    }

    #[test]
    fn normalize_collapses_and_caps() {
        assert_eq!(normalize_text("  a \n\n b\t c  "), "a b c");
        let long = "word ".repeat(100_000);
        assert!(normalize_text(&long).chars().count() <= CONTENT_MAX_TEXT_CHARS);
    }

    #[test]
    fn snippet_finds_first_term_with_context() {
        let text = "The bursar confirmed the school fees receipt was issued in December.";
        let snippet = make_snippet(text, &["receipt".to_string()]).unwrap();
        assert!(snippet.contains("receipt"));
        assert!(make_snippet(text, &["banana".to_string()]).is_none());
        // Prefix match mirrors FTS behaviour.
        assert!(make_snippet(text, &["recei".to_string()]).is_some());
    }

    #[test]
    fn indexable_extensions() {
        assert!(is_content_indexable("PDF"));
        assert!(is_content_indexable("docx"));
        assert!(is_content_indexable("xlsx"));
        assert!(!is_content_indexable("mp4"));
        assert!(!is_content_indexable("exe"));
    }
}
