//! SQLite bounded activity buffer. Summaries never include raw typed characters.

use rusqlite::{Connection, params};

use super::config::ActivityConfig;
use super::privacy::summary_has_typed_chars;

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRow {
    pub at_ms: i64,
    pub kind: String,
    pub summary: String,
    pub bundle_id: Option<String>,
}

#[cfg(test)]
pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS activity_buffer (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at_ms INTEGER NOT NULL,
            kind TEXT NOT NULL,
            summary TEXT NOT NULL,
            bundle_id TEXT
        );
        ",
    )
    .map_err(|e| e.to_string())
}

pub fn append_conn(
    conn: &Connection,
    at_ms: i64,
    kind: &str,
    summary: &str,
    bundle_id: Option<&str>,
) -> Result<(), String> {
    if summary_has_typed_chars(summary) {
        return Err("activity summary must not store typed characters".into());
    }
    conn.execute(
        "INSERT INTO activity_buffer(at_ms, kind, summary, bundle_id) VALUES(?1, ?2, ?3, ?4)",
        params![at_ms, kind, summary, bundle_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn trim_conn(conn: &Connection, now_ms: i64, cfg: &ActivityConfig) -> Result<(), String> {
    let cutoff = now_ms.saturating_sub(cfg.buffer_max_age.as_millis() as i64);
    conn.execute(
        "DELETE FROM activity_buffer WHERE at_ms < ?1",
        params![cutoff],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM activity_buffer WHERE id NOT IN (
            SELECT id FROM activity_buffer ORDER BY id DESC LIMIT ?1
        )",
        params![cfg.buffer_max_rows as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Recent compact summaries for the sidecar judge. Never includes typed characters.
pub fn recent_summaries(conn: &Connection, limit: usize) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT summary FROM activity_buffer ORDER BY id DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![limit as i64], |row| row.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    out.reverse();
    Ok(out)
}

pub fn clear_conn(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM activity_buffer", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
pub fn load_conn(conn: &Connection) -> Result<Vec<ActivityRow>, String> {
    let mut stmt = conn
        .prepare("SELECT at_ms, kind, summary, bundle_id FROM activity_buffer ORDER BY id ASC")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ActivityRow {
                at_ms: row.get(0)?,
                kind: row.get(1)?,
                summary: row.get(2)?,
                bundle_id: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

#[cfg(test)]
pub fn count_conn(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM activity_buffer", [], |row| row.get(0))
        .map_err(|e| e.to_string())
}
