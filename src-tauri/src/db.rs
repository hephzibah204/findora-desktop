//! SQLite index: schema, settings persistence, stats and search.
//! The database lives in the app data directory and never leaves
//! the laptop. WAL mode lets search read while a scan writes.
//!
//! Phase 2/3 tables: extracted file content (FTS5), smart
//! collections, tags/favourites/notes keyed by path, and the
//! scheduled-cleanup history. Extracted text stays local, like the
//! index itself; nothing here is ever uploaded.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::classify::CATEGORIES;
use crate::query::parse_query;

pub const LARGE_FILE_BYTES: i64 = 100 * 1024 * 1024;
pub const RECENT_WINDOW_SECS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRecord {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub folder: String,
    pub extension: String,
    pub category: String,
    pub size_bytes: i64,
    pub modified_at: i64,
    pub created_at: Option<i64>,
    pub favourite: bool,
    pub tags: Vec<String>,
    pub note: Option<String>,
    /// Short extract around the first content match, when the query
    /// matched inside the file's text.
    pub content_snippet: Option<String>,
    pub matched_in_content: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryStat {
    pub category: String,
    pub count: i64,
    pub total_bytes: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub total_count: i64,
    pub total_bytes: i64,
    pub categories: Vec<CategoryStat>,
    pub recent_count: i64,
    pub large_count: i64,
    pub last_scan_at: Option<i64>,
    pub scanning: bool,
}

/// Scheduled auto-cleanup settings. Only allowlisted junk
/// categories can ever run (filtered again in cleanup.rs); review
/// categories (old installers, Recycle Bin) are refused there.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoCleanupSettings {
    #[serde(default)]
    pub enabled: bool,
    /// 0 = Sunday .. 6 = Saturday (local time).
    #[serde(default)]
    pub weekday: u32,
    #[serde(default = "default_cleanup_hour")]
    pub hour: u32,
    #[serde(default)]
    pub minute: u32,
    #[serde(default = "default_cleanup_categories")]
    pub category_ids: Vec<String>,
}

fn default_cleanup_hour() -> u32 {
    10
}

fn default_cleanup_categories() -> Vec<String> {
    [
        "user_temp",
        "windows_temp",
        "thumbnail_cache",
        "directx_shader_cache",
        "crash_dumps",
        "chrome_cache",
        "edge_cache",
        "firefox_cache",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

impl Default for AutoCleanupSettings {
    fn default() -> Self {
        AutoCleanupSettings {
            enabled: false,
            weekday: 0,
            hour: default_cleanup_hour(),
            minute: 0,
            category_ids: default_cleanup_categories(),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub roots: Vec<String>,
    pub include_project_folders: bool,
    /// Live folder watching keeps the index fresh (Phase 2).
    #[serde(default = "default_true")]
    pub watch_folders: bool,
    /// Closing the window hides to the tray instead of quitting.
    /// Default off: close quits unless Abiodun turns it on.
    #[serde(default)]
    pub close_to_tray: bool,
    /// Extract document text locally for content search.
    #[serde(default = "default_true")]
    pub content_indexing: bool,
    #[serde(default)]
    pub auto_cleanup: AutoCleanupSettings,
    /// User-picked WhatsApp media folder, if auto-detection fails.
    #[serde(default)]
    pub whatsapp_folder: Option<String>,
}

impl Settings {
    pub fn with_roots(roots: Vec<String>) -> Self {
        Settings {
            roots,
            include_project_folders: false,
            watch_folders: true,
            close_to_tray: false,
            content_indexing: true,
            auto_cleanup: AutoCleanupSettings::default(),
            whatsapp_folder: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    /// Sidebar category: all | recent | large | videos | documents |
    /// pictures | audio | archives | installers | other
    pub category: String,
    /// modified | size | name
    pub sort: String,
    pub limit: i64,
    pub offset: i64,
    /// Exact folder prefix filter (disk-map drill-in).
    #[serde(default)]
    pub folder_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<FileRecord>,
    pub total: i64,
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn open_database(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS files (
           id INTEGER PRIMARY KEY,
           path TEXT NOT NULL UNIQUE,
           name TEXT NOT NULL,
           folder TEXT NOT NULL,
           extension TEXT NOT NULL,
           category TEXT NOT NULL,
           size_bytes INTEGER NOT NULL,
           modified_at INTEGER NOT NULL,
           created_at INTEGER
         );
         CREATE INDEX IF NOT EXISTS idx_files_category ON files(category);
         CREATE INDEX IF NOT EXISTS idx_files_modified ON files(modified_at DESC);
         CREATE INDEX IF NOT EXISTS idx_files_size ON files(size_bytes DESC);
         CREATE INDEX IF NOT EXISTS idx_files_folder ON files(folder);
         CREATE VIRTUAL TABLE IF NOT EXISTS files_fts USING fts5(
           name, path, content='files', content_rowid='id'
         );
         CREATE TRIGGER IF NOT EXISTS files_ai AFTER INSERT ON files BEGIN
           INSERT INTO files_fts(rowid, name, path) VALUES (new.id, new.name, new.path);
         END;
         CREATE TRIGGER IF NOT EXISTS files_ad AFTER DELETE ON files BEGIN
           INSERT INTO files_fts(files_fts, rowid, name, path)
             VALUES ('delete', old.id, old.name, old.path);
         END;
         CREATE TRIGGER IF NOT EXISTS files_au AFTER UPDATE ON files BEGIN
           INSERT INTO files_fts(files_fts, rowid, name, path)
             VALUES ('delete', old.id, old.name, old.path);
           INSERT INTO files_fts(rowid, name, path) VALUES (new.id, new.name, new.path);
         END;
         CREATE TABLE IF NOT EXISTS meta (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS file_content (
           file_id INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
           text TEXT NOT NULL,
           source_modified INTEGER NOT NULL,
           source_size INTEGER NOT NULL,
           indexed_at INTEGER NOT NULL
         );
         CREATE VIRTUAL TABLE IF NOT EXISTS file_content_fts USING fts5(
           text, content='file_content', content_rowid='file_id'
         );
         CREATE TRIGGER IF NOT EXISTS file_content_ai AFTER INSERT ON file_content BEGIN
           INSERT INTO file_content_fts(rowid, text) VALUES (new.file_id, new.text);
         END;
         CREATE TRIGGER IF NOT EXISTS file_content_ad AFTER DELETE ON file_content BEGIN
           INSERT INTO file_content_fts(file_content_fts, rowid, text)
             VALUES ('delete', old.file_id, old.text);
         END;
         CREATE TRIGGER IF NOT EXISTS file_content_au AFTER UPDATE ON file_content BEGIN
           INSERT INTO file_content_fts(file_content_fts, rowid, text)
             VALUES ('delete', old.file_id, old.text);
           INSERT INTO file_content_fts(rowid, text) VALUES (new.file_id, new.text);
         END;
         CREATE TABLE IF NOT EXISTS collections (
           id INTEGER PRIMARY KEY,
           name TEXT NOT NULL UNIQUE,
           query TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS file_tags (
           path TEXT NOT NULL,
           tag TEXT NOT NULL,
           PRIMARY KEY (path, tag)
         );
         CREATE TABLE IF NOT EXISTS favourites (
           path TEXT PRIMARY KEY,
           added_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS notes (
           path TEXT PRIMARY KEY,
           note TEXT NOT NULL,
           updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS cleanup_history (
           id INTEGER PRIMARY KEY,
           ran_at INTEGER NOT NULL,
           trigger TEXT NOT NULL,
           categories TEXT NOT NULL,
           freed_bytes INTEGER NOT NULL,
           skipped_count INTEGER NOT NULL,
           detail TEXT NOT NULL
         );",
    )
    .map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |row| {
        row.get::<_, String>(0)
    })
    .ok()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn load_settings(conn: &Connection, default_roots: Vec<String>) -> Settings {
    if let Some(raw) = meta_get(conn, "settings") {
        if let Ok(settings) = serde_json::from_str::<Settings>(&raw) {
            return settings;
        }
    }
    Settings::with_roots(default_roots)
}

pub fn save_settings(conn: &Connection, settings: &Settings) -> Result<(), String> {
    let raw = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    meta_set(conn, "settings", &raw)
}

pub fn get_stats(conn: &Connection, scanning: bool) -> Result<Stats, String> {
    let (total_count, total_bytes): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM files",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|e| e.to_string())?;

    let mut categories = Vec::new();
    for category in CATEGORIES {
        let (count, bytes): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(size_bytes), 0) FROM files WHERE category = ?1",
                params![category],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| e.to_string())?;
        categories.push(CategoryStat {
            category: category.to_string(),
            count,
            total_bytes: bytes,
        });
    }

    let recent_since = now_secs() - RECENT_WINDOW_SECS;
    let recent_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE modified_at >= ?1",
            params![recent_since],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let large_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM files WHERE size_bytes >= ?1",
            params![LARGE_FILE_BYTES],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    Ok(Stats {
        total_count,
        total_bytes,
        categories,
        recent_count,
        large_count,
        last_scan_at: meta_get(conn, "last_scan_at").and_then(|v| v.parse().ok()),
        scanning,
    })
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn fts_term_expr(term: &str) -> String {
    format!("\"{}\"*", term.replace('"', ""))
}

pub fn search_files(conn: &Connection, request: &SearchRequest) -> Result<SearchResponse, String> {
    let parsed = parse_query(&request.query);
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    fn push_clause(
        clauses: &mut Vec<String>,
        values: &mut Vec<Box<dyn rusqlite::types::ToSql>>,
        clause: String,
        value: Box<dyn rusqlite::types::ToSql>,
    ) {
        clauses.push(clause);
        values.push(value);
    }

    // Sidebar category.
    match request.category.as_str() {
        "all" | "" => {}
        "recent" => push_clause(&mut clauses, &mut values, 
            "f.modified_at >= ?".to_string(),
            Box::new(now_secs() - RECENT_WINDOW_SECS),
        ),
        "large" => push_clause(&mut clauses, &mut values, "f.size_bytes >= ?".to_string(), Box::new(LARGE_FILE_BYTES)),
        other if CATEGORIES.contains(&other) => {
            push_clause(&mut clauses, &mut values, "f.category = ?".to_string(), Box::new(other.to_string()))
        }
        _ => {}
    }

    // Query-syntax filters.
    if let Some(category) = &parsed.category {
        push_clause(&mut clauses, &mut values, "f.category = ?".to_string(), Box::new(category.clone()));
    }
    if let Some(extension) = &parsed.extension {
        push_clause(&mut clauses, &mut values, "f.extension = ?".to_string(), Box::new(extension.clone()));
    }
    if let (Some(op), Some(bytes)) = (parsed.size_op, parsed.size_bytes) {
        // `op` comes from a fixed whitelist in query.rs, never raw input.
        push_clause(&mut clauses, &mut values, format!("f.size_bytes {op} ?"), Box::new(bytes));
    }
    if let Some(from) = parsed.modified_from {
        push_clause(&mut clauses, &mut values, "f.modified_at >= ?".to_string(), Box::new(from));
    }
    if let Some(to) = parsed.modified_to {
        push_clause(&mut clauses, &mut values, "f.modified_at <= ?".to_string(), Box::new(to));
    }
    if let Some(folder) = &parsed.folder {
        push_clause(&mut clauses, &mut values, 
            "f.folder LIKE ? ESCAPE '\\'".to_string(),
            Box::new(format!("%{}%", escape_like(folder))),
        );
    }
    if let Some(folder_path) = &request.folder_path {
        let trimmed = folder_path.trim_end_matches(['\\', '/']);
        if !trimmed.is_empty() {
            clauses.push("(f.folder = ? OR f.folder LIKE ? ESCAPE '\\')".to_string());
            values.push(Box::new(trimmed.to_string()));
            values.push(Box::new(format!(
                "{}\\%",
                escape_like(trimmed)
            )));
        }
    }
    for tag in &parsed.tags {
        push_clause(&mut clauses, &mut values, 
            "f.path IN (SELECT path FROM file_tags WHERE lower(tag) = ?)".to_string(),
            Box::new(tag.clone()),
        );
    }
    if let Some(favourite) = parsed.favourite {
        clauses.push(if favourite {
            "f.path IN (SELECT path FROM favourites)".to_string()
        } else {
            "f.path NOT IN (SELECT path FROM favourites)".to_string()
        });
    }
    // Plain terms match name/path OR extracted content; content:
    // terms match extracted content only. Each term is its own
    // clause so every term must match somewhere.
    for term in &parsed.terms {
        clauses.push(
            "(f.id IN (SELECT rowid FROM files_fts WHERE files_fts MATCH ?)
              OR f.id IN (SELECT rowid FROM file_content_fts
                          WHERE file_content_fts MATCH ?))"
                .to_string(),
        );
        values.push(Box::new(fts_term_expr(term)));
        values.push(Box::new(fts_term_expr(term)));
    }
    for term in &parsed.content_terms {
        push_clause(&mut clauses, &mut values, 
            "f.id IN (SELECT rowid FROM file_content_fts WHERE file_content_fts MATCH ?)"
                .to_string(),
            Box::new(fts_term_expr(term)),
        );
    }

    let where_clause = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    let order_clause = match request.sort.as_str() {
        "size" => " ORDER BY f.size_bytes DESC, f.modified_at DESC",
        "name" => " ORDER BY f.name COLLATE NOCASE ASC",
        _ => " ORDER BY f.modified_at DESC, f.name COLLATE NOCASE ASC",
    };

    let count_sql = format!("SELECT COUNT(*) FROM files f{where_clause}");
    let total: i64 = conn
        .query_row(
            &count_sql,
            rusqlite::params_from_iter(values.iter()),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    let limit = request.limit.clamp(1, 500);
    let offset = request.offset.max(0);
    let items_sql = format!(
        "SELECT f.id, f.path, f.name, f.folder, f.extension, f.category,
                f.size_bytes, f.modified_at, f.created_at,
                fav.path IS NOT NULL, notes.note
         FROM files f
         LEFT JOIN favourites fav ON fav.path = f.path
         LEFT JOIN notes ON notes.path = f.path
         {where_clause}{order_clause} LIMIT {limit} OFFSET {offset}"
    );
    let mut stmt = conn.prepare(&items_sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values.iter()), |row| {
            Ok(FileRecord {
                id: row.get(0)?,
                path: row.get(1)?,
                name: row.get(2)?,
                folder: row.get(3)?,
                extension: row.get(4)?,
                category: row.get(5)?,
                size_bytes: row.get(6)?,
                modified_at: row.get(7)?,
                created_at: row.get(8)?,
                favourite: row.get::<_, i64>(9)? != 0,
                tags: Vec::new(),
                note: row.get(10)?,
                content_snippet: None,
                matched_in_content: false,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|e| e.to_string())?);
    }
    drop(stmt);

    // Tags and content snippets for the page being returned.
    let snippet_terms: Vec<String> = parsed
        .terms
        .iter()
        .chain(parsed.content_terms.iter())
        .cloned()
        .collect();
    for item in &mut items {
        item.tags = tags_for_path(conn, &item.path);
        if !snippet_terms.is_empty() {
            if let Some(text) = content_text(conn, item.id) {
                if let Some(snippet) = crate::content::make_snippet(&text, &snippet_terms) {
                    item.content_snippet = Some(snippet);
                    item.matched_in_content = true;
                }
            }
        }
    }

    Ok(SearchResponse { items, total })
}

pub fn content_text(conn: &Connection, file_id: i64) -> Option<String> {
    conn.query_row(
        "SELECT text FROM file_content WHERE file_id = ?1",
        params![file_id],
        |row| row.get::<_, String>(0),
    )
    .ok()
}

/// Files whose extracted text is missing or stale (source changed).
/// Returns (id, path, extension, size_bytes, modified_at).
pub fn content_candidates(
    conn: &Connection,
    extensions: &[&str],
    max_size_bytes: i64,
) -> Result<Vec<(i64, String, String, i64, i64)>, String> {
    let placeholders = extensions
        .iter()
        .map(|_| "?")
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT f.id, f.path, f.extension, f.size_bytes, f.modified_at
         FROM files f LEFT JOIN file_content c ON c.file_id = f.id
         WHERE f.extension IN ({placeholders})
           AND f.size_bytes <= ?
           AND (c.file_id IS NULL
                OR c.source_modified != f.modified_at
                OR c.source_size != f.size_bytes)
         ORDER BY f.modified_at DESC"
    );
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = extensions
        .iter()
        .map(|e| Box::new(e.to_string()) as Box<dyn rusqlite::types::ToSql>)
        .collect();
    values.push(Box::new(max_size_bytes));
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut candidates = Vec::new();
    for row in rows {
        candidates.push(row.map_err(|e| e.to_string())?);
    }
    Ok(candidates)
}

pub fn upsert_content(
    conn: &Connection,
    file_id: i64,
    text: &str,
    source_modified: i64,
    source_size: i64,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO file_content(file_id, text, source_modified, source_size, indexed_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(file_id) DO UPDATE SET
           text = excluded.text,
           source_modified = excluded.source_modified,
           source_size = excluded.source_size,
           indexed_at = excluded.indexed_at",
        params![file_id, text, source_modified, source_size, now_secs()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// (files with extracted text, documents still pending)
pub fn content_counts(
    conn: &Connection,
    extensions: &[&str],
    max_size_bytes: i64,
) -> (i64, i64) {
    let indexed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM file_content WHERE length(text) > 0",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let pending = content_candidates(conn, extensions, max_size_bytes)
        .map(|c| c.len() as i64)
        .unwrap_or(0);
    (indexed, pending)
}

// ------------------------------------------------------------------
// Smart collections
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: Option<i64>,
    pub name: String,
    pub query: String,
    pub builtin: bool,
    pub count: i64,
}

/// Built-in collections are just saved searches, computed fresh so
/// their date bounds stay correct.
pub fn builtin_collections() -> Vec<(String, String)> {
    let now = chrono::Local::now();
    let recent = (now - chrono::Duration::days(30)).format("%Y-%m-%d");
    let old = (now - chrono::Duration::days(90)).format("%Y-%m-%d");
    let year = now.format("%Y");
    vec![
        (
            "Large PDFs".to_string(),
            "ext:pdf size:>10mb".to_string(),
        ),
        (
            "Recent downloads".to_string(),
            format!("folder:Downloads date:>{recent}"),
        ),
        (
            "Videos this year".to_string(),
            format!("type:video date:{year}"),
        ),
        (
            "Old installers".to_string(),
            format!("type:installer date:<{old}"),
        ),
        ("Favourites".to_string(), "fav:yes".to_string()),
    ]
}

fn collection_count(conn: &Connection, query: &str) -> i64 {
    search_files(
        conn,
        &SearchRequest {
            query: query.to_string(),
            category: "all".to_string(),
            sort: "modified".to_string(),
            limit: 1,
            offset: 0,
            folder_path: None,
        },
    )
    .map(|r| r.total)
    .unwrap_or(0)
}

pub fn list_collections(conn: &Connection) -> Result<Vec<Collection>, String> {
    let mut collections: Vec<Collection> = builtin_collections()
        .into_iter()
        .map(|(name, query)| Collection {
            count: collection_count(conn, &query),
            id: None,
            name,
            query,
            builtin: true,
        })
        .collect();
    let mut stmt = conn
        .prepare("SELECT id, name, query FROM collections ORDER BY name COLLATE NOCASE")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (id, name, query) = row.map_err(|e| e.to_string())?;
        collections.push(Collection {
            count: collection_count(conn, &query),
            id: Some(id),
            name,
            query,
            builtin: false,
        });
    }
    Ok(collections)
}

pub fn create_collection(conn: &Connection, name: &str, query: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the collection a name.".to_string());
    }
    if builtin_collections().iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Err(format!("\"{name}\" is a built-in collection name. Pick another."));
    }
    conn.execute(
        "INSERT INTO collections(name, query, created_at) VALUES (?1, ?2, ?3)",
        params![name, query.trim(), now_secs()],
    )
    .map(|_| ())
    .map_err(|_| format!("A collection named \"{name}\" already exists."))
}

pub fn update_collection(
    conn: &Connection,
    id: i64,
    name: &str,
    query: &str,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the collection a name.".to_string());
    }
    let changed = conn
        .execute(
            "UPDATE collections SET name = ?1, query = ?2 WHERE id = ?3",
            params![name, query.trim(), id],
        )
        .map_err(|_| format!("A collection named \"{name}\" already exists."))?;
    if changed == 0 {
        return Err("That collection no longer exists.".to_string());
    }
    Ok(())
}

pub fn delete_collection(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM collections WHERE id = ?1", params![id])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------
// Tags, favourites, notes (keyed by path, survive rescans)
// ------------------------------------------------------------------

/// Pure tag normalisation: trimmed, spaces become hyphens so the
/// tag: search syntax stays one token, capped length.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let tag = raw
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .trim_matches('-')
        .to_string();
    if tag.is_empty() || tag.chars().count() > 40 {
        None
    } else {
        Some(tag)
    }
}

pub fn tags_for_path(conn: &Connection, path: &str) -> Vec<String> {
    let Ok(mut stmt) =
        conn.prepare("SELECT tag FROM file_tags WHERE path = ?1 ORDER BY tag COLLATE NOCASE")
    else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![path], |row| row.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

pub fn set_favourite(conn: &Connection, path: &str, favourite: bool) -> Result<(), String> {
    if favourite {
        conn.execute(
            "INSERT INTO favourites(path, added_at) VALUES (?1, ?2)
             ON CONFLICT(path) DO NOTHING",
            params![path, now_secs()],
        )
    } else {
        conn.execute("DELETE FROM favourites WHERE path = ?1", params![path])
    }
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn add_tag(conn: &Connection, path: &str, raw_tag: &str) -> Result<Vec<String>, String> {
    let tag = normalize_tag(raw_tag)
        .ok_or_else(|| "Tags must be 1-40 characters.".to_string())?;
    conn.execute(
        "INSERT INTO file_tags(path, tag) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        params![path, tag],
    )
    .map_err(|e| e.to_string())?;
    Ok(tags_for_path(conn, path))
}

pub fn remove_tag(conn: &Connection, path: &str, tag: &str) -> Result<Vec<String>, String> {
    conn.execute(
        "DELETE FROM file_tags WHERE path = ?1 AND lower(tag) = lower(?2)",
        params![path, tag],
    )
    .map_err(|e| e.to_string())?;
    Ok(tags_for_path(conn, path))
}

pub fn set_note(conn: &Connection, path: &str, note: &str) -> Result<(), String> {
    let note = note.trim();
    if note.is_empty() {
        conn.execute("DELETE FROM notes WHERE path = ?1", params![path])
    } else {
        conn.execute(
            "INSERT INTO notes(path, note, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET note = excluded.note,
               updated_at = excluded.updated_at",
            params![path, note, now_secs()],
        )
    }
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Drop tags/favourites/notes whose file left the index.
pub fn prune_orphan_meta(conn: &Connection) {
    for table in ["file_tags", "favourites", "notes"] {
        let _ = conn.execute(
            &format!("DELETE FROM {table} WHERE path NOT IN (SELECT path FROM files)"),
            [],
        );
    }
}

/// Move the index row (and its tags/favourite/note) to a new path
/// after a rename/organise move performed by Findora itself.
pub fn rename_index_path(conn: &Connection, old_path: &str, new_path: &str) -> Result<(), String> {
    let new_path_obj = Path::new(new_path);
    let name = new_path_obj
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let folder = new_path_obj
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension = new_path_obj
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let category = crate::classify::category_for_extension(&extension);
    conn.execute(
        "UPDATE files SET path = ?1, name = ?2, folder = ?3,
           extension = ?4, category = ?5 WHERE path = ?6",
        params![new_path, name, folder, extension, category, old_path],
    )
    .map_err(|e| e.to_string())?;
    for table in ["file_tags", "favourites", "notes"] {
        let _ = conn.execute(
            &format!("UPDATE {table} SET path = ?1 WHERE path = ?2"),
            params![new_path, old_path],
        );
    }
    Ok(())
}

// ------------------------------------------------------------------
// Disk map
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSize {
    pub path: String,
    pub name: String,
    pub total_bytes: i64,
    pub file_count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskMap {
    /// Folder being viewed, or null for the scan-roots overview.
    pub root: Option<String>,
    pub total_bytes: i64,
    pub file_count: i64,
    /// Immediate child folders (treemap cells), largest first.
    pub children: Vec<FolderSize>,
    pub largest_folders: Vec<FolderSize>,
    pub largest_files: Vec<FileRecord>,
}

/// Pure aggregation: given (folder, size) rows and a root, bucket
/// each file under its immediate child folder of the root. Files
/// directly in the root land in a "(files here)" bucket.
pub fn aggregate_children(
    root: &str,
    entries: &[(String, i64)],
) -> Vec<FolderSize> {
    use std::collections::BTreeMap;
    let root_norm = root.trim_end_matches(['\\', '/']).to_string();
    let prefix = format!("{root_norm}\\");
    let prefix_fwd = format!("{root_norm}/");
    let mut buckets: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for (folder, size) in entries {
        let child_path = if folder == &root_norm {
            root_norm.clone()
        } else if let Some(rest) = folder.strip_prefix(&prefix) {
            let first = rest.split(['\\', '/']).next().unwrap_or(rest);
            format!("{root_norm}\\{first}")
        } else if let Some(rest) = folder.strip_prefix(&prefix_fwd) {
            let first = rest.split(['\\', '/']).next().unwrap_or(rest);
            format!("{root_norm}\\{first}")
        } else {
            continue;
        };
        let entry = buckets.entry(child_path).or_insert((0, 0));
        entry.0 += size;
        entry.1 += 1;
    }
    let mut children: Vec<FolderSize> = buckets
        .into_iter()
        .map(|(path, (total_bytes, file_count))| {
            let name = if path == root_norm {
                "(files here)".to_string()
            } else {
                Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone())
            };
            FolderSize {
                path,
                name,
                total_bytes,
                file_count,
            }
        })
        .collect();
    children.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
    children
}

pub fn disk_map(
    conn: &Connection,
    root: Option<&str>,
    scan_roots: &[String],
) -> Result<DiskMap, String> {
    // All (folder, size) rows; the index is metadata-sized, this is
    // one pass in Rust rather than many SQL round trips.
    let entries: Vec<(String, i64)> = {
        let mut stmt = conn
            .prepare("SELECT folder, size_bytes FROM files")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row.map_err(|e| e.to_string())?);
        }
        entries
    };

    let children = match root {
        Some(root) => aggregate_children(root, &entries),
        None => {
            // Overview: one cell per scan root.
            let mut cells: Vec<FolderSize> = scan_roots
                .iter()
                .map(|scan_root| {
                    let prefix = format!("{}\\", scan_root.trim_end_matches(['\\', '/']));
                    let mut total = 0i64;
                    let mut count = 0i64;
                    for (folder, size) in &entries {
                        if folder == scan_root.trim_end_matches(['\\', '/'])
                            || folder.starts_with(&prefix)
                        {
                            total += size;
                            count += 1;
                        }
                    }
                    FolderSize {
                        name: Path::new(scan_root)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| scan_root.clone()),
                        path: scan_root.clone(),
                        total_bytes: total,
                        file_count: count,
                    }
                })
                .filter(|cell| cell.file_count > 0)
                .collect();
            cells.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
            cells
        }
    };

    let total_bytes: i64 = children.iter().map(|c| c.total_bytes).sum();
    let file_count: i64 = children.iter().map(|c| c.file_count).sum();

    // Largest folders overall (or under the viewed root).
    let largest_folders = {
        use std::collections::BTreeMap;
        let mut by_folder: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        for (folder, size) in &entries {
            if let Some(root) = root {
                let prefix = format!("{}\\", root.trim_end_matches(['\\', '/']));
                if folder != root.trim_end_matches(['\\', '/'])
                    && !folder.starts_with(&prefix)
                {
                    continue;
                }
            }
            let entry = by_folder.entry(folder.clone()).or_insert((0, 0));
            entry.0 += size;
            entry.1 += 1;
        }
        let mut folders: Vec<FolderSize> = by_folder
            .into_iter()
            .map(|(path, (total_bytes, file_count))| FolderSize {
                name: Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone()),
                path,
                total_bytes,
                file_count,
            })
            .collect();
        folders.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
        folders.truncate(15);
        folders
    };

    let largest_files = search_files(
        conn,
        &SearchRequest {
            query: String::new(),
            category: "all".to_string(),
            sort: "size".to_string(),
            limit: 15,
            offset: 0,
            folder_path: root.map(|r| r.to_string()),
        },
    )?
    .items;

    Ok(DiskMap {
        root: root.map(|r| r.to_string()),
        total_bytes,
        file_count,
        children,
        largest_folders,
        largest_files,
    })
}

// ------------------------------------------------------------------
// Scheduled-cleanup history
// ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupHistoryEntry {
    pub id: i64,
    pub ran_at: i64,
    /// "scheduled" | "manual"
    pub trigger: String,
    pub categories: Vec<String>,
    pub freed_bytes: i64,
    pub skipped_count: i64,
    pub detail: String,
}

pub fn record_cleanup_history(
    conn: &Connection,
    trigger: &str,
    categories: &[String],
    freed_bytes: u64,
    skipped_count: u64,
    detail: &str,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO cleanup_history(ran_at, trigger, categories, freed_bytes, skipped_count, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            now_secs(),
            trigger,
            serde_json::to_string(categories).unwrap_or_else(|_| "[]".to_string()),
            freed_bytes as i64,
            skipped_count as i64,
            detail
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn list_cleanup_history(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<CleanupHistoryEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, ran_at, trigger, categories, freed_bytes, skipped_count, detail
             FROM cleanup_history ORDER BY ran_at DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![limit.clamp(1, 100)], |row| {
            let categories_raw: String = row.get(3)?;
            Ok(CleanupHistoryEntry {
                id: row.get(0)?,
                ran_at: row.get(1)?,
                trigger: row.get(2)?,
                categories: serde_json::from_str(&categories_raw).unwrap_or_default(),
                freed_bytes: row.get(4)?,
                skipped_count: row.get(5)?,
                detail: row.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(|e| e.to_string())?);
    }
    Ok(entries)
}

// ------------------------------------------------------------------
// Index maintenance shared by scan / watcher / duplicates
// ------------------------------------------------------------------

/// Duplicate candidates from the index: files over 1 MB whose size
/// is shared by at least one other indexed file, largest first.
/// Content hashing (cleanup::scan_duplicates) decides real groups.
pub fn duplicate_candidates(
    conn: &Connection,
    min_size_bytes: i64,
) -> Result<Vec<(String, String, i64, i64)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT path, name, size_bytes, modified_at FROM files
             WHERE size_bytes > ?1
               AND size_bytes IN (
                 SELECT size_bytes FROM files
                 WHERE size_bytes > ?1
                 GROUP BY size_bytes HAVING COUNT(*) > 1
               )
             ORDER BY size_bytes DESC, path ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![min_size_bytes], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut candidates = Vec::new();
    for row in rows {
        candidates.push(row.map_err(|e| e.to_string())?);
    }
    Ok(candidates)
}

pub fn delete_index_path(conn: &Connection, path: &str) -> Result<(), String> {
    conn.execute("DELETE FROM files WHERE path = ?1", params![path])
        .map_err(|e| e.to_string())?;
    for table in ["file_tags", "favourites", "notes"] {
        let _ = conn.execute(
            &format!("DELETE FROM {table} WHERE path = ?1"),
            params![path],
        );
    }
    Ok(())
}

/// Remove index rows under a folder prefix (watched folder deleted
/// or renamed away). Returns rows removed.
pub fn delete_index_under_prefix(conn: &Connection, prefix: &str) -> Result<u64, String> {
    let trimmed = prefix.trim_end_matches(['\\', '/']);
    let like = format!("{}\\%", escape_like(trimmed));
    let changed = conn
        .execute(
            "DELETE FROM files WHERE folder = ?1 OR folder LIKE ?2 ESCAPE '\\'",
            params![trimmed, like],
        )
        .map_err(|e| e.to_string())?;
    prune_orphan_meta(conn);
    Ok(changed as u64)
}

pub fn path_is_indexed(conn: &Connection, path: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM files WHERE path = ?1",
        params![path],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count > 0)
    .unwrap_or(false)
}

pub fn file_id_for_path(conn: &Connection, path: &str) -> Option<i64> {
    conn.query_row(
        "SELECT id FROM files WHERE path = ?1",
        params![path],
        |row| row.get::<_, i64>(0),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn aggregate_children_buckets_by_immediate_child() {
        let entries = vec![
            (r"C:\Users\a\Documents".to_string(), 100),
            (r"C:\Users\a\Documents\School".to_string(), 300),
            (r"C:\Users\a\Documents\School\2026".to_string(), 200),
            (r"C:\Users\a\Documents\Tax".to_string(), 50),
            (r"C:\Users\a\Pictures".to_string(), 999),
        ];
        let children = aggregate_children(r"C:\Users\a\Documents", &entries);
        assert_eq!(children.len(), 3);
        assert_eq!(children[0].name, "School");
        assert_eq!(children[0].total_bytes, 500);
        assert_eq!(children[0].file_count, 2);
        assert_eq!(children[1].name, "(files here)");
        assert_eq!(children[1].total_bytes, 100);
        assert_eq!(children[2].name, "Tax");
    }

    #[test]
    fn tag_normalisation() {
        assert_eq!(normalize_tag("  school fees ").as_deref(), Some("school-fees"));
        assert_eq!(normalize_tag("tax").as_deref(), Some("tax"));
        assert_eq!(normalize_tag("   "), None);
        assert_eq!(normalize_tag(&"x".repeat(41)), None);
    }

    #[test]
    fn builtin_collection_queries_parse() {
        for (name, query) in builtin_collections() {
            let parsed = parse_query(&query);
            assert!(
                parsed.terms.is_empty(),
                "builtin {name} query {query} leaked terms {:?}",
                parsed.terms
            );
        }
        let large_pdfs = &builtin_collections()[0].1;
        let parsed = parse_query(large_pdfs);
        assert_eq!(parsed.extension.as_deref(), Some("pdf"));
        assert_eq!(parsed.size_bytes, Some(10 * 1024 * 1024));
    }

    #[test]
    fn settings_back_compat_defaults() {
        // Settings saved by the MVP (roots + project toggle only)
        // must load with Phase 2/3 defaults.
        let raw = r#"{"roots":["C:\\Users\\a\\Documents"],"includeProjectFolders":false}"#;
        let settings: Settings = serde_json::from_str(raw).unwrap();
        assert!(settings.watch_folders);
        assert!(!settings.close_to_tray);
        assert!(settings.content_indexing);
        assert!(!settings.auto_cleanup.enabled);
        assert_eq!(settings.auto_cleanup.weekday, 0);
    }
}
