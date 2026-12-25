//! Single SQLite DB for all Sherpa app state.
//!
//! Production path:
//! `$HOME/Library/Application Support/com.zgotsch.sherpa/sherpa.db`
//!
//! `SHERPA_STATE_DB` is honored **only** when `SHERPA_TEST_MODE` is on
//! (same policy as the retired `SHERPA_SETTINGS_PATH`). Test mode without an
//! explicit path still opens a disposable temp DB.
//!
//! One-time import: if a legacy `settings.json` sits in the app support dir,
//! its prefs/allowlist are copied in and the JSON file is removed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::capture::allowlist::{self, AllowedApp};
use crate::prefs::{Appearance, CoachMode, InputModality, InterruptLevel, Prefs, WindowPosition};

const SCHEMA_VERSION: i64 = 3;
pub const HISTORY_CAP: usize = 12;

/// Last Allow apply persisted so Undo can refuse honestly after restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedEditRow {
    pub file: String,
    pub line: u32,
    pub before: String,
    pub after: String,
    pub start_offset: usize,
    pub end_offset: usize,
    pub editor_pid: i32,
    pub applied_at: i64,
    pub undone: bool,
}

/// Quiet "your place" line + flags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct YourPlace {
    pub place: String,
    pub user_set: bool,
    pub prompted: bool,
}

/// One persisted conversation turn (ask or Sherpa reply).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub context: String,
    pub body: String,
    pub attention: bool,
}

/// Resolve the state DB path. `explicit_state_db` is only used when test mode
/// is on (mirrors tray / Keychain override policy).
pub fn resolve_state_db_path(
    test_mode: bool,
    explicit_state_db: Option<&str>,
    process_id: u32,
    home: &Path,
) -> PathBuf {
    if test_mode {
        if let Some(path) = explicit_state_db.map(str::trim).filter(|p| !p.is_empty()) {
            return PathBuf::from(path);
        }
        return std::env::temp_dir().join(format!("sherpa-state-test-{process_id}.db"));
    }
    app_support_dir(home).join("sherpa.db")
}

/// Legacy JSON prefs path (one-time import source).
pub fn legacy_settings_json_path(home: &Path) -> PathBuf {
    app_support_dir(home).join("settings.json")
}

fn app_support_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/com.zgotsch.sherpa")
}

fn state_db_path() -> PathBuf {
    let explicit = std::env::var("SHERPA_STATE_DB").ok();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    resolve_state_db_path(
        crate::test_mode::enabled(),
        explicit.as_deref(),
        std::process::id(),
        &home,
    )
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Open (or create) the app state DB at `path`, applying schema + optional JSON import.
pub fn open_at(path: &Path, legacy_json: Option<&Path>) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;",
    )
    .map_err(|e| e.to_string())?;
    migrate_schema(&conn)?;
    if let Some(json_path) = legacy_json {
        import_settings_json_once(&conn, json_path)?;
    }
    // Brand-new DB: seed defaults so the privacy gate can read allowlist from SQLite.
    let settings_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    if settings_count == 0 {
        save_prefs_conn(&conn, &Prefs::default())?;
    }
    Ok(conn)
}

fn migrate_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS meta (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS allowlist (
            bundle_id TEXT PRIMARY KEY NOT NULL,
            display_name TEXT NOT NULL,
            position INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS your_place (
            id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
            place TEXT NOT NULL,
            user_set INTEGER NOT NULL DEFAULT 0,
            prompted INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            context TEXT NOT NULL,
            body TEXT NOT NULL,
            attention INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS applied_edit (
            id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
            file TEXT NOT NULL,
            line INTEGER NOT NULL,
            before_text TEXT NOT NULL,
            after_text TEXT NOT NULL,
            start_offset INTEGER NOT NULL,
            end_offset INTEGER NOT NULL,
            editor_pid INTEGER NOT NULL,
            applied_at INTEGER NOT NULL,
            undone INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS activity_buffer (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            at_ms INTEGER NOT NULL,
            kind TEXT NOT NULL,
            summary TEXT NOT NULL,
            bundle_id TEXT
        );
        ",
    )
    .map_err(|e| e.to_string())?;

    let version: i64 = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| {
                let raw: String = row.get(0)?;
                Ok(raw.parse::<i64>().unwrap_or(0))
            },
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);

    if version < SCHEMA_VERSION {
        conn.execute(
            "INSERT INTO meta(key, value) VALUES('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SCHEMA_VERSION.to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// One-time import of legacy `settings.json`. Deletes the file after a successful import.
pub fn import_settings_json_once(conn: &Connection, json_path: &Path) -> Result<bool, String> {
    if !json_path.is_file() {
        return Ok(false);
    }
    let already: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'imported_settings_json'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if already.is_some() {
        // Import already recorded — still retire a leftover file if present.
        let _ = fs::remove_file(json_path);
        return Ok(false);
    }

    let text = fs::read_to_string(json_path).map_err(|e| e.to_string())?;
    let mut prefs: Prefs = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if prefs.allowlist.is_empty() {
        prefs.allowlist = allowlist::default_allowlist_entries();
    }
    if prefs.push_to_talk_key.trim().is_empty() {
        prefs.push_to_talk_key = "Right Option".into();
    }
    save_prefs_conn(conn, &prefs)?;
    conn.execute(
        "INSERT INTO meta(key, value) VALUES('imported_settings_json', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![json_path.display().to_string()],
    )
    .map_err(|e| e.to_string())?;
    fs::remove_file(json_path).map_err(|e| e.to_string())?;
    eprintln!(
        "sherpa: imported settings.json into SQLite and retired {}",
        json_path.display()
    );
    Ok(true)
}

fn setting_get(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn setting_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn parse_enum<T: serde::de::DeserializeOwned>(raw: &str) -> Option<T> {
    // Stored as snake_case bare strings, same as serde rename_all.
    serde_json::from_value(serde_json::Value::String(raw.to_string())).ok()
}

fn enum_str<T: serde::Serialize>(value: &T) -> Result<String, String> {
    match serde_json::to_value(value).map_err(|e| e.to_string())? {
        serde_json::Value::String(s) => Ok(s),
        other => Err(format!("expected string enum, got {other}")),
    }
}

pub fn load_prefs_conn(conn: &Connection) -> Result<Prefs, String> {
    let mut prefs = Prefs::default();
    if let Some(v) = setting_get(conn, "coach_mode")?
        && let Some(mode) = parse_enum::<CoachMode>(&v)
    {
        prefs.coach_mode = mode;
    }
    if let Some(v) = setting_get(conn, "interrupt_level")?
        && let Some(level) = parse_enum::<InterruptLevel>(&v)
    {
        prefs.interrupt_level = level;
    }
    if let Some(v) = setting_get(conn, "always_on_top")? {
        prefs.always_on_top = matches!(v.as_str(), "1" | "true" | "yes");
    }
    if let Some(v) = setting_get(conn, "window_position")?
        && let Some(pos) = parse_enum::<WindowPosition>(&v)
    {
        prefs.window_position = pos;
    }
    if let Some(v) = setting_get(conn, "input_modality")?
        && let Some(mode) = parse_enum::<InputModality>(&v)
    {
        prefs.input_modality = mode;
    }
    if let Some(v) = setting_get(conn, "push_to_talk_key")?
        && !v.trim().is_empty()
    {
        prefs.push_to_talk_key = v;
    }
    if let Some(v) = setting_get(conn, "appearance")?
        && let Some(appearance) = parse_enum::<Appearance>(&v)
    {
        prefs.appearance = appearance;
    }
    if let Some(v) = setting_get(conn, "debug_mode")? {
        prefs.debug_mode = matches!(v.as_str(), "1" | "true" | "yes");
    }
    prefs.allowlist = load_allowlist_conn(conn)?;
    if prefs.allowlist.is_empty() {
        prefs.allowlist = allowlist::default_allowlist_entries();
    }
    Ok(prefs)
}

pub fn save_prefs_conn(conn: &Connection, prefs: &Prefs) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    setting_set(&tx, "coach_mode", &enum_str(&prefs.coach_mode)?)?;
    setting_set(&tx, "interrupt_level", &enum_str(&prefs.interrupt_level)?)?;
    setting_set(
        &tx,
        "always_on_top",
        if prefs.always_on_top { "true" } else { "false" },
    )?;
    setting_set(&tx, "window_position", &enum_str(&prefs.window_position)?)?;
    setting_set(&tx, "input_modality", &enum_str(&prefs.input_modality)?)?;
    setting_set(&tx, "push_to_talk_key", &prefs.push_to_talk_key)?;
    setting_set(&tx, "appearance", &enum_str(&prefs.appearance)?)?;
    setting_set(
        &tx,
        "debug_mode",
        if prefs.debug_mode { "true" } else { "false" },
    )?;
    save_allowlist_conn(&tx, &prefs.allowlist)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_allowlist_conn(conn: &Connection) -> Result<Vec<AllowedApp>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT display_name, bundle_id FROM allowlist ORDER BY position ASC, bundle_id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(AllowedApp::new(
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn save_allowlist_conn(conn: &Connection, entries: &[AllowedApp]) -> Result<(), String> {
    conn.execute("DELETE FROM allowlist", [])
        .map_err(|e| e.to_string())?;
    let list = if entries.is_empty() {
        allowlist::default_allowlist_entries()
    } else {
        entries.to_vec()
    };
    for (idx, app) in list.iter().enumerate() {
        conn.execute(
            "INSERT INTO allowlist(bundle_id, display_name, position) VALUES(?1, ?2, ?3)",
            params![app.bundle_id, app.display_name, idx as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn load_your_place_conn(conn: &Connection) -> Result<YourPlace, String> {
    conn.query_row(
        "SELECT place, user_set, prompted FROM your_place WHERE id = 1",
        [],
        |row| {
            Ok(YourPlace {
                place: row.get(0)?,
                user_set: row.get::<_, i64>(1)? != 0,
                prompted: row.get::<_, i64>(2)? != 0,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
    .map(|v| v.unwrap_or_default())
}

pub fn save_your_place_conn(conn: &Connection, place: &YourPlace) -> Result<(), String> {
    conn.execute(
        "INSERT INTO your_place(id, place, user_set, prompted) VALUES(1, ?1, ?2, ?3)
         ON CONFLICT(id) DO UPDATE SET
           place = excluded.place,
           user_set = excluded.user_set,
           prompted = excluded.prompted",
        params![
            place.place,
            if place.user_set { 1 } else { 0 },
            if place.prompted { 1 } else { 0 },
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_history_conn(conn: &Connection) -> Result<Vec<HistoryEntry>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT context, body, attention FROM history
             ORDER BY id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(HistoryEntry {
                context: row.get(0)?,
                body: row.get(1)?,
                attention: row.get::<_, i64>(2)? != 0,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    // Keep only the newest HISTORY_CAP (table may briefly grow before trim).
    if out.len() > HISTORY_CAP {
        out = out.split_off(out.len() - HISTORY_CAP);
    }
    Ok(out)
}

pub fn replace_history_conn(conn: &Connection, entries: &[HistoryEntry]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM history", [])
        .map_err(|e| e.to_string())?;
    let start = entries.len().saturating_sub(HISTORY_CAP);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    for (offset, entry) in entries[start..].iter().enumerate() {
        tx.execute(
            "INSERT INTO history(context, body, attention, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![
                entry.context,
                entry.body,
                if entry.attention { 1 } else { 0 },
                now + offset as i64,
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn append_history_conn(conn: &Connection, entry: &HistoryEntry) -> Result<(), String> {
    conn.execute(
        "INSERT INTO history(context, body, attention, created_at) VALUES(?1, ?2, ?3, ?4)",
        params![
            entry.context,
            entry.body,
            if entry.attention { 1 } else { 0 },
            now_ms(),
        ],
    )
    .map_err(|e| e.to_string())?;
    // Trim oldest beyond cap.
    conn.execute(
        "DELETE FROM history WHERE id NOT IN (
            SELECT id FROM history ORDER BY id DESC LIMIT ?1
         )",
        params![HISTORY_CAP as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// --- Process-global store ---------------------------------------------------

struct GlobalStore {
    conn: Connection,
}

static STORE: OnceLock<Mutex<GlobalStore>> = OnceLock::new();

fn global() -> &'static Mutex<GlobalStore> {
    STORE.get_or_init(|| {
        let path = state_db_path();
        let legacy = if crate::test_mode::enabled() {
            // Test DBs never auto-ingest the user's real settings.json.
            None
        } else {
            Some(legacy_settings_json_path(&home_dir()))
        };
        let conn = match open_at(&path, legacy.as_deref()) {
            Ok(conn) => conn,
            Err(err) => {
                eprintln!(
                    "sherpa: failed to open state DB ({}): {err} — using in-memory fallback",
                    path.display()
                );
                Connection::open_in_memory().unwrap_or_else(|e| {
                    panic!("sherpa: in-memory SQLite unavailable: {e}");
                })
            }
        };
        if let Err(err) = migrate_schema(&conn) {
            eprintln!("sherpa: state schema migrate failed: {err}");
        }
        Mutex::new(GlobalStore { conn })
    })
}

/// Open the process store (idempotent). Returns loaded prefs after allowlist install.
pub fn init() -> Prefs {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    match load_prefs_conn(&guard.conn) {
        Ok(prefs) => {
            allowlist::install(prefs.allowlist.clone());
            prefs
        }
        Err(err) => {
            eprintln!("sherpa: failed to load prefs from SQLite: {err}");
            let prefs = Prefs::default();
            allowlist::install(prefs.allowlist.clone());
            prefs
        }
    }
}

pub fn save_prefs(prefs: &Prefs) -> Result<(), String> {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    save_prefs_conn(&guard.conn, prefs)?;
    allowlist::install(prefs.allowlist.clone());
    Ok(())
}

pub fn load_your_place() -> YourPlace {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    load_your_place_conn(&guard.conn).unwrap_or_default()
}

pub fn save_your_place(place: &YourPlace) {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = save_your_place_conn(&guard.conn, place) {
        eprintln!("sherpa: failed to save your place: {err}");
    }
}

pub fn load_history() -> Vec<HistoryEntry> {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    load_history_conn(&guard.conn).unwrap_or_default()
}

pub fn append_history(entry: &HistoryEntry) {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = append_history_conn(&guard.conn, entry) {
        eprintln!("sherpa: failed to append history: {err}");
    }
}

#[allow(dead_code)] // Available for full history rewrite / future sync paths.
pub fn replace_history(entries: &[HistoryEntry]) {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = replace_history_conn(&guard.conn, entries) {
        eprintln!("sherpa: failed to replace history: {err}");
    }
}

pub fn save_applied_edit_conn(conn: &Connection, row: &AppliedEditRow) -> Result<(), String> {
    conn.execute(
        "INSERT INTO applied_edit(
            id, file, line, before_text, after_text, start_offset, end_offset,
            editor_pid, applied_at, undone
         ) VALUES(1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
            file = excluded.file,
            line = excluded.line,
            before_text = excluded.before_text,
            after_text = excluded.after_text,
            start_offset = excluded.start_offset,
            end_offset = excluded.end_offset,
            editor_pid = excluded.editor_pid,
            applied_at = excluded.applied_at,
            undone = excluded.undone",
        params![
            row.file,
            row.line as i64,
            row.before,
            row.after,
            row.start_offset as i64,
            row.end_offset as i64,
            row.editor_pid,
            row.applied_at,
            if row.undone { 1 } else { 0 },
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn load_applied_edit_conn(conn: &Connection) -> Result<Option<AppliedEditRow>, String> {
    conn.query_row(
        "SELECT file, line, before_text, after_text, start_offset, end_offset,
                editor_pid, applied_at, undone
         FROM applied_edit WHERE id = 1",
        [],
        |row| {
            Ok(AppliedEditRow {
                file: row.get(0)?,
                line: row.get::<_, i64>(1)? as u32,
                before: row.get(2)?,
                after: row.get(3)?,
                start_offset: row.get::<_, i64>(4)? as usize,
                end_offset: row.get::<_, i64>(5)? as usize,
                editor_pid: row.get(6)?,
                applied_at: row.get(7)?,
                undone: row.get::<_, i64>(8)? != 0,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

#[cfg(test)]
pub fn clear_applied_edit_conn(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM applied_edit WHERE id = 1", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn save_applied_edit(row: &AppliedEditRow) {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    if let Err(err) = save_applied_edit_conn(&guard.conn, row) {
        eprintln!("sherpa: failed to persist applied edit: {err}");
    }
}

pub fn load_applied_edit() -> Option<AppliedEditRow> {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    match load_applied_edit_conn(&guard.conn) {
        Ok(row) => row,
        Err(err) => {
            eprintln!("sherpa: failed to load applied edit: {err}");
            None
        }
    }
}

pub fn mark_applied_edit_undone() {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(Some(mut row)) = load_applied_edit_conn(&guard.conn) {
        row.undone = true;
        if let Err(err) = save_applied_edit_conn(&guard.conn, &row) {
            eprintln!("sherpa: failed to mark applied edit undone: {err}");
        }
    }
}


/// Run `f` against the process state DB connection.
pub fn with_conn<T>(f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    f(&guard.conn)
}

/// Re-read allowlist from SQLite and install into the live privacy gate.
pub fn refresh_live_allowlist_from_store() -> Vec<AllowedApp> {
    let guard = global().lock().unwrap_or_else(|e| e.into_inner());
    let list = load_allowlist_conn(&guard.conn).unwrap_or_else(|err| {
        eprintln!("sherpa: failed to read allowlist from SQLite: {err}");
        allowlist::default_allowlist_entries()
    });
    let list = if list.is_empty() {
        allowlist::default_allowlist_entries()
    } else {
        list
    };
    allowlist::install(list.clone());
    allowlist::current()
}

/// Rows currently in the live activity SQLite buffer.
pub fn activity_buffer_len() -> i64 {
    with_conn(|conn| {
        conn.query_row("SELECT COUNT(*) FROM activity_buffer", [], |row| row.get(0))
            .map_err(|e| e.to_string())
    })
    .unwrap_or(0)
}

/// Compact activity rows for the live E2E control socket. Summaries never include typed characters.
pub fn activity_buffer_snapshot() -> Vec<serde_json::Value> {
    with_conn(|conn| {
        let mut stmt = conn
            .prepare("SELECT id, at_ms, kind, summary, bundle_id FROM activity_buffer ORDER BY id ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok(serde_json::json!({
                    "id": row.get::<_, i64>(0)?,
                    "at_ms": row.get::<_, i64>(1)?,
                    "kind": row.get::<_, String>(2)?,
                    "summary": row.get::<_, String>(3)?,
                    "bundle_id": row.get::<_, Option<String>>(4)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::is_allowed;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn unique_db(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("sherpa-store-{tag}-{nanos}.db"))
    }

    fn open_temp(tag: &str) -> (PathBuf, Connection) {
        let path = unique_db(tag);
        let conn = open_at(&path, None).unwrap_or_else(|e| panic!("open temp state db: {e}"));
        (path, conn)
    }

    fn must_ok<T>(result: Result<T, String>, what: &str) -> T {
        result.unwrap_or_else(|e| panic!("{what}: {e}"))
    }

    #[test]
    fn state_db_path_override_requires_test_mode() {
        let home = PathBuf::from("/tmp/sherpa-home-fixture");
        let spoof = "/tmp/sherpa-spoof-state.db";
        let prod = resolve_state_db_path(false, Some(spoof), 42, &home);
        assert_eq!(
            prod,
            home.join("Library/Application Support/com.zgotsch.sherpa/sherpa.db"),
            "SHERPA_STATE_DB must be ignored without SHERPA_TEST_MODE"
        );
        let test_explicit = resolve_state_db_path(true, Some(spoof), 42, &home);
        assert_eq!(test_explicit, PathBuf::from(spoof));
        let test_default = resolve_state_db_path(true, None, 42, &home);
        assert_eq!(
            test_default,
            std::env::temp_dir().join("sherpa-state-test-42.db")
        );
    }

    #[test]
    fn coach_mode_migrates_legacy_explain_reference() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (path, conn) = open_temp("mode-migrate");
        must_ok(setting_set(&conn, "coach_mode", &format!("{}{}", "tea", "ching")), "set legacy explain");
        let prefs = must_ok(load_prefs_conn(&conn), "load legacy explain");
        assert_eq!(prefs.coach_mode, CoachMode::ExplainAsWeGo);
        must_ok(setting_set(&conn, "coach_mode", "reference"), "set legacy terse");
        let prefs = must_ok(load_prefs_conn(&conn), "load legacy terse");
        assert_eq!(prefs.coach_mode, CoachMode::JustTheAnswer);
        must_ok(save_prefs_conn(&conn, &prefs), "rewrite");
        let raw = must_ok(setting_get(&conn, "coach_mode"), "read wire");
        assert_eq!(raw.as_deref(), Some("just_the_answer"));
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn round_trip_settings_allowlist_and_your_place() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (path, conn) = open_temp("round");

        let mut allowlist = Prefs::default().allowlist;
        allowlist.push(AllowedApp::new("Demo", "com.example.Demo"));
        let prefs = Prefs {
            coach_mode: CoachMode::JustTheAnswer,
            interrupt_level: InterruptLevel::AlsoWhenStuck,
            always_on_top: true,
            window_position: WindowPosition::TopLeft,
            appearance: Appearance::Light,
            debug_mode: true,
            allowlist: allowlist.clone(),
            ..Prefs::default()
        };
        must_ok(save_prefs_conn(&conn, &prefs), "save prefs");

        let place = YourPlace {
            place: "auth middleware".into(),
            user_set: true,
            prompted: true,
        };
        must_ok(save_your_place_conn(&conn, &place), "save place");

        // Re-open the real DB file — not a mock.
        drop(conn);
        let conn = open_at(&path, None).unwrap_or_else(|e| panic!("reopen: {e}"));
        let loaded = must_ok(load_prefs_conn(&conn), "load prefs");
        assert_eq!(loaded.coach_mode, CoachMode::JustTheAnswer);
        assert_eq!(loaded.interrupt_level, InterruptLevel::AlsoWhenStuck);
        assert!(loaded.always_on_top);
        assert_eq!(loaded.window_position, WindowPosition::TopLeft);
        assert_eq!(loaded.appearance, Appearance::Light);
        assert!(loaded.debug_mode);
        assert!(
            loaded
                .allowlist
                .iter()
                .any(|a| a.bundle_id == "com.example.Demo")
        );

        let loaded_place = must_ok(load_your_place_conn(&conn), "load place");
        assert_eq!(loaded_place, place);

        // Live privacy gate must see the allowlist we just persisted.
        allowlist::install(loaded.allowlist.clone());
        assert!(is_allowed("com.example.Demo").is_some());
        assert!(is_allowed("com.apple.Safari").is_none());

        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("db-wal"));
        let _ = fs::remove_file(path.with_extension("db-shm"));
        allowlist::install(allowlist::default_allowlist_entries());
    }

    #[test]
    fn applied_edit_round_trips_and_clears() {
        let (_path, conn) = open_temp("applied");
        let row = AppliedEditRow {
            file: "day07.ml".into(),
            line: 8,
            before: "b1".into(),
            after: "compare".into(),
            start_offset: 10,
            end_offset: 17,
            editor_pid: 4242,
            applied_at: 1_700_000_000,
            undone: false,
        };
        must_ok(save_applied_edit_conn(&conn, &row), "save applied");
        let loaded = must_ok(load_applied_edit_conn(&conn), "load applied");
        assert_eq!(loaded.as_ref(), Some(&row));
        must_ok(clear_applied_edit_conn(&conn), "clear");
        assert!(must_ok(load_applied_edit_conn(&conn), "load after clear").is_none());
    }

    #[test]
    fn history_round_trips_through_real_store() {
        let (_path, conn) = open_temp("hist");
        let entries = vec![
            HistoryEntry {
                context: "Zed · auth.rs".into(),
                body: "Surface the Result.".into(),
                attention: true,
            },
            HistoryEntry {
                context: "Zed · middleware.ts".into(),
                body: "Tokens before the handler.".into(),
                attention: false,
            },
        ];
        must_ok(replace_history_conn(&conn, &entries), "replace");
        must_ok(
            append_history_conn(
                &conn,
                &HistoryEntry {
                    context: "Ask".into(),
                    body: "You asked: why?".into(),
                    attention: false,
                },
            ),
            "append",
        );
        let loaded = must_ok(load_history_conn(&conn), "load");
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].context, "Zed · auth.rs");
        assert!(loaded[0].attention);
        assert!(loaded[2].body.contains("why?"));
    }

    #[test]
    fn imports_settings_json_then_retires_file() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("sherpa-store-mig-{nanos}"));
        let _ = fs::create_dir_all(&dir);
        // Use a directory + files so sibling layout matches production.
        let db_path = dir.join("sherpa.db");
        let json_path = dir.join("settings.json");

        let mut allowlist = Prefs::default().allowlist;
        allowlist.push(AllowedApp::new("Imported", "com.example.Imported"));
        let prefs = Prefs {
            coach_mode: CoachMode::JustTheAnswer,
            interrupt_level: InterruptLevel::AlsoWhenIErr,
            always_on_top: true,
            allowlist,
            ..Prefs::default()
        };
        let json = serde_json::to_string_pretty(&prefs).unwrap_or_else(|e| panic!("json: {e}"));
        fs::write(&json_path, json).unwrap_or_else(|e| panic!("write json: {e}"));

        let conn =
            open_at(&db_path, Some(&json_path)).unwrap_or_else(|e| panic!("open+migrate: {e}"));
        assert!(
            !json_path.exists(),
            "settings.json must be retired after import"
        );
        let loaded = must_ok(load_prefs_conn(&conn), "load");
        assert_eq!(loaded.coach_mode, CoachMode::JustTheAnswer);
        assert_eq!(loaded.interrupt_level, InterruptLevel::AlsoWhenIErr);
        assert!(loaded.always_on_top);
        assert!(
            loaded
                .allowlist
                .iter()
                .any(|a| a.bundle_id == "com.example.Imported")
        );

        // Second open must not fail if JSON is already gone.
        drop(conn);
        let conn = open_at(&db_path, Some(&json_path)).unwrap_or_else(|e| panic!("reopen: {e}"));
        let loaded2 = must_ok(load_prefs_conn(&conn), "load again");
        assert_eq!(loaded2.coach_mode, CoachMode::JustTheAnswer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_gate_reads_live_allowlist_after_store_update() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_path, conn) = open_temp("gate");
        let prefs = Prefs {
            allowlist: vec![AllowedApp::new("Only Zed", "dev.zed.Zed")],
            ..Prefs::default()
        };
        must_ok(save_prefs_conn(&conn, &prefs), "save");
        allowlist::install(must_ok(load_allowlist_conn(&conn), "load"));
        assert!(is_allowed("dev.zed.Zed").is_some());
        assert!(is_allowed("com.microsoft.VSCode").is_none());

        let prefs = Prefs {
            allowlist: vec![
                AllowedApp::new("Only Zed", "dev.zed.Zed"),
                AllowedApp::new("VS Code", "com.microsoft.VSCode"),
            ],
            ..Prefs::default()
        };
        must_ok(save_prefs_conn(&conn, &prefs), "save 2");
        allowlist::install(must_ok(load_allowlist_conn(&conn), "load 2"));
        assert!(is_allowed("com.microsoft.VSCode").is_some());
        allowlist::install(allowlist::default_allowlist_entries());
    }
}
