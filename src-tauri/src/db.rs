//! SQLite index: schema, settings persistence, stats and search.
//! The database lives in the app data directory and never leaves
//! the laptop. WAL mode lets search read while a scan writes.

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub roots: Vec<String>,
    pub include_project_folders: bool,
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
    Settings {
        roots: default_roots,
        include_project_folders: false,
    }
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

pub fn search_files(conn: &Connection, request: &SearchRequest) -> Result<SearchResponse, String> {
    let parsed = parse_query(&request.query);
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    let mut push = |clause: String, value: Box<dyn rusqlite::types::ToSql>| {
        clauses.push(clause);
        values.push(value);
    };

    // Sidebar category.
    match request.category.as_str() {
        "all" | "" => {}
        "recent" => push(
            "f.modified_at >= ?".to_string(),
            Box::new(now_secs() - RECENT_WINDOW_SECS),
        ),
        "large" => push("f.size_bytes >= ?".to_string(), Box::new(LARGE_FILE_BYTES)),
        other if CATEGORIES.contains(&other) => {
            push("f.category = ?".to_string(), Box::new(other.to_string()))
        }
        _ => {}
    }

    // Query-syntax filters.
    if let Some(category) = &parsed.category {
        push("f.category = ?".to_string(), Box::new(category.clone()));
    }
    if let Some(extension) = &parsed.extension {
        push("f.extension = ?".to_string(), Box::new(extension.clone()));
    }
    if let (Some(op), Some(bytes)) = (parsed.size_op, parsed.size_bytes) {
        // `op` comes from a fixed whitelist in query.rs, never raw input.
        push(format!("f.size_bytes {op} ?"), Box::new(bytes));
    }
    if let Some(from) = parsed.modified_from {
        push("f.modified_at >= ?".to_string(), Box::new(from));
    }
    if let Some(to) = parsed.modified_to {
        push("f.modified_at <= ?".to_string(), Box::new(to));
    }
    if let Some(folder) = &parsed.folder {
        push(
            "f.folder LIKE ? ESCAPE '\\'".to_string(),
            Box::new(format!("%{}%", escape_like(folder))),
        );
    }

    let use_fts = !parsed.terms.is_empty();
    if use_fts {
        let match_expr = parsed
            .terms
            .iter()
            .map(|term| format!("\"{}\"*", term.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" AND ");
        // FTS clause must be bound in position; keep it first by
        // inserting at the front of both lists.
        clauses.insert(0, "files_fts MATCH ?".to_string());
        values.insert(0, Box::new(match_expr));
    }

    let from_clause = if use_fts {
        "FROM files f JOIN files_fts ON files_fts.rowid = f.id"
    } else {
        "FROM files f"
    };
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

    let count_sql = format!("SELECT COUNT(*) {from_clause}{where_clause}");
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
                f.size_bytes, f.modified_at, f.created_at
         {from_clause}{where_clause}{order_clause} LIMIT {limit} OFFSET {offset}"
    );
    let mut stmt = conn.prepare(&items_sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(
            rusqlite::params_from_iter(values.iter()),
            |row| {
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
                })
            },
        )
        .map_err(|e| e.to_string())?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row.map_err(|e| e.to_string())?);
    }

    Ok(SearchResponse { items, total })
}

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
        .map(|_| ())
        .map_err(|e| e.to_string())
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
