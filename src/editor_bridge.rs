//! Editor integration seam for Show line jumps and write-with-permission applies.
//!
//! Production jumps and Allow/Undo go through the macOS Accessibility (AX) seam
//! (`editor_ax`). Callers must never claim a buffer write when `applied` is false.

use std::sync::{Mutex, OnceLock};

/// A concrete line-scoped edit Sherpa may apply only after Allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditProposal {
    pub file: String,
    pub line: u32,
    pub rationale: String,
    /// Short scope line, e.g. "edits line 8 only".
    pub scope: String,
    pub before: String,
    pub after: String,
}

/// AX selected-text range (UTF-16-ish index as reported by the editor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRange {
    pub location: i64,
    pub length: i64,
}

/// Result of a successful editor cursor jump (real backends only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpResult {
    pub file: String,
    pub line: u32,
    /// Prior caret line when the backend actually read it (for Back label).
    pub was_line: Option<u32>,
    /// Full prior selection so Back can restore line + column.
    pub was_range: Option<SelectionRange>,
    /// Editor process targeted for the jump (Back must reuse it).
    pub editor_pid: Option<i32>,
    /// False when the caret moved but scroll-into-view failed — notice must not
    /// imply the line is on screen.
    pub scrolled: bool,
}

/// Context for a jump / restore — never inferred from frontmost (Sherpa may be front).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpContext {
    pub paused: bool,
    pub editor_pid: Option<i32>,
}

impl JumpContext {
    pub fn new(paused: bool, editor_pid: Option<i32>) -> Self {
        Self {
            paused,
            editor_pid,
        }
    }
}

/// Result of applying an allowed edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyResult {
    pub file: String,
    pub line: u32,
    /// True only when the buffer was actually written.
    pub applied: bool,
    /// Honest status for the UI (never claim success when `applied` is false).
    pub note: String,
}

pub const EDITOR_NOT_CONNECTED: &str = "Editor control not connected yet";
#[cfg(test)]
pub const EDIT_NOT_APPLIED: &str =
    "Allow recorded. Editor write is not connected yet — nothing was changed in the buffer.";
pub const PAUSED_NO_JUMP: &str = "Unpause Sherpa to use Show line.";
pub const PAUSED_NO_APPLY: &str = "Unpause Sherpa to apply an edit.";
pub const FILE_NOT_OPEN: &str =
    "That file isn't open in the editor. Open it, then Show line.";
pub const NO_EDITOR: &str =
    "No allowlisted editor remembered. Focus VS Code, Zed, or Cursor, then Show line.";
pub const BUFFER_MISMATCH: &str =
    "Buffer changed — that line no longer matches. Nothing was written.";
pub const UNDO_BUFFER_CHANGED: &str =
    "Couldn't undo — the buffer changed since Allow. Nothing was reverted.";
pub const NOTHING_TO_UNDO: &str = "Nothing to undo — no edit was applied to the buffer.";
/// Verify-after-write failed and the buffer is no longer identical to the pre-write read.
pub const UNEXPECTED_EDIT: &str =
    "Editor changed the buffer, but not to the edit we sent. Check the file before retrying.";
/// Undo verify-after-write failed and the buffer is no longer identical to the pre-undo read.
/// Must not claim “Nothing was reverted” when something did change.
pub const UNEXPECTED_UNDO: &str =
    "Editor changed the buffer during Undo, but not back to the prior text. Check the file before retrying.";
/// Allow worker panicked — write may have landed; never claim the buffer is unchanged.
pub const APPLY_PANIC: &str =
    "Apply failed unexpectedly. Check the file before retrying.";
/// Undo worker panicked — revert may be partial; never claim nothing changed.
pub const UNDO_PANIC: &str =
    "Undo failed unexpectedly. Check the file before retrying.";


fn strip_file_url(document: &str) -> String {
    let path = document
        .strip_prefix("file://")
        .or_else(|| document.strip_prefix("file:"))
        .unwrap_or(document);
    let path = path.split('?').next().unwrap_or(path);
    percent_decode(path)
}

/// Decode `%XX` sequences in AXDocument paths (`my%20file.ml` → `my file.ml`).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn path_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Exact path / basename match against AXDocument (never substring / ends_with).
fn document_matches_expected(expected_file: &str, document: &str) -> bool {
    let expected = expected_file.trim();
    if expected.is_empty() {
        return false;
    }
    let path = strip_file_url(document);
    let path = path.trim();
    if path.is_empty() {
        return false;
    }
    let path_norm = path.replace('\\', "/").to_ascii_lowercase();
    // Decode expected too so a comment that somehow carries %20 still matches.
    let expected_norm = percent_decode(expected)
        .replace('\\', "/")
        .to_ascii_lowercase();

    // Comment carries a path → require that path suffix (or equality), not basename alone.
    if expected_norm.contains('/') {
        return path_norm == expected_norm
            || path_norm.ends_with(&format!("/{expected_norm}"));
    }

    // Basename only: exact equality (day07.ml ≠ day07.mli; main.rs ≠ domain.rs).
    path_basename(&path_norm) == expected_norm.as_str()
}

fn is_filename_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Whole-filename token match with boundaries — never a bare substring.
fn title_has_filename_token(title: &str, filename: &str) -> bool {
    let title_l = title.to_ascii_lowercase();
    let file_l = filename.to_ascii_lowercase();
    if file_l.is_empty() {
        return false;
    }
    let hay = title_l.as_bytes();
    let needle = file_l.as_bytes();
    let mut from = 0;
    while from + needle.len() <= hay.len() {
        if let Some(rel) = title_l[from..].find(&file_l) {
            let i = from + rel;
            let before_ok = i == 0 || !is_filename_token_char(hay[i - 1]);
            let after = i + needle.len();
            let after_ok = after >= hay.len() || !is_filename_token_char(hay[after]);
            if before_ok && after_ok {
                return true;
            }
            from = i + 1;
            continue;
        }
        break;
    }
    false
}

/// Whether `expected_file` matches an editor window's document URL and/or title.
///
/// When **AXDocument is present**, it alone decides (exact basename, or full-path
/// suffix when the comment carries a path). Title is consulted only when there is
/// no document — and then only as a **whole filename token**, never a substring
/// (`day07.ml` must not match `day07.mli`; `main.rs` must not match `domain.rs`).
pub fn file_matches_window(
    expected_file: &str,
    document: Option<&str>,
    title: Option<&str>,
) -> bool {
    let expected_raw = expected_file.trim();
    if expected_raw.is_empty() {
        return false;
    }
    // Non-empty AXDocument → decide on document alone (ignore a matching title).
    if let Some(doc) = document.map(str::trim).filter(|d| !d.is_empty()) {
        return document_matches_expected(expected_raw, doc);
    }
    let basename = path_basename(expected_raw);
    if basename.is_empty() {
        return false;
    }
    title.is_some_and(|t| title_has_filename_token(t, basename))
}

/// Editor-facing operations.
pub trait EditorBridge: Send + Sync {
    fn jump_to_line(
        &self,
        file: &str,
        line: u32,
        ctx: JumpContext,
    ) -> Result<JumpResult, String>;

    /// Restore a prior selection (Back). Same pause / file / app checks as jump.
    fn restore_selection(
        &self,
        file: &str,
        range: SelectionRange,
        ctx: JumpContext,
    ) -> Result<(), String>;

    fn apply_edit(
        &self,
        proposal: &EditProposal,
        ctx: JumpContext,
    ) -> Result<ApplyResult, String>;
    fn undo_last_apply(&self, ctx: JumpContext) -> Result<(), String>;
}

/// Shared preflight: pause and editor pid. No AX / no claims.
pub fn jump_preflight(ctx: JumpContext) -> Result<i32, String> {
    if ctx.paused {
        return Err(PAUSED_NO_JUMP.into());
    }
    ctx.editor_pid.ok_or_else(|| NO_EDITOR.to_string())
}

/// Same pause / pid gate as jump, with apply-specific pause copy.
pub fn apply_preflight(ctx: JumpContext) -> Result<i32, String> {
    if ctx.paused {
        return Err(PAUSED_NO_APPLY.into());
    }
    ctx.editor_pid.ok_or_else(|| NO_EDITOR.to_string())
}

/// Honest stub: refuses jumps and does not write the buffer (tests only).
#[cfg(test)]
#[derive(Debug, Default)]
pub struct StubEditorBridge {
    last_allowed: Mutex<Option<EditProposal>>,
    last_applied: Mutex<Option<EditProposal>>,
}

#[cfg(test)]
impl StubEditorBridge {
    pub fn new() -> Self {
        Self {
            last_allowed: Mutex::new(None),
            last_applied: Mutex::new(None),
        }
    }

    pub fn last_allowed(&self) -> Option<EditProposal> {
        self.last_allowed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn last_applied(&self) -> Option<EditProposal> {
        self.last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[cfg(test)]
impl EditorBridge for StubEditorBridge {
    fn jump_to_line(
        &self,
        _file: &str,
        _line: u32,
        ctx: JumpContext,
    ) -> Result<JumpResult, String> {
        jump_preflight(ctx)?;
        Err(EDITOR_NOT_CONNECTED.into())
    }

    fn restore_selection(
        &self,
        _file: &str,
        _range: SelectionRange,
        ctx: JumpContext,
    ) -> Result<(), String> {
        jump_preflight(ctx)?;
        Err(EDITOR_NOT_CONNECTED.into())
    }

    fn apply_edit(
        &self,
        proposal: &EditProposal,
        ctx: JumpContext,
    ) -> Result<ApplyResult, String> {
        apply_preflight(ctx)?;
        *self
            .last_allowed
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(proposal.clone());
        Ok(ApplyResult {
            file: proposal.file.clone(),
            line: proposal.line,
            applied: false,
            note: EDIT_NOT_APPLIED.into(),
        })
    }

    fn undo_last_apply(&self, ctx: JumpContext) -> Result<(), String> {
        apply_preflight(ctx)?;
        let applied = self
            .last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if applied.is_some() {
            Ok(())
        } else {
            Err(NOTHING_TO_UNDO.into())
        }
    }
}

/// Production bridge: real AX jumps + Allow/Undo buffer edits.
#[derive(Debug, Default)]
pub struct LiveEditorBridge {
    /// Test-only: when set, skip AX and return this error after preflight.
    #[cfg(test)]
    pub test_ax_error: Mutex<Option<String>>,
}

impl LiveEditorBridge {
    pub fn new() -> Self {
        Self {
            #[cfg(test)]
            test_ax_error: Mutex::new(None),
        }
    }
}

impl EditorBridge for LiveEditorBridge {
    fn jump_to_line(
        &self,
        file: &str,
        line: u32,
        ctx: JumpContext,
    ) -> Result<JumpResult, String> {
        let pid = jump_preflight(ctx)?;
        #[cfg(test)]
        {
            if let Some(err) = self
                .test_ax_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(err);
            }
        }
        #[cfg(target_os = "macos")]
        {
            crate::editor_ax::jump_to_line(file, line, pid)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (file, line, pid);
            Err(EDITOR_NOT_CONNECTED.into())
        }
    }

    fn restore_selection(
        &self,
        file: &str,
        range: SelectionRange,
        ctx: JumpContext,
    ) -> Result<(), String> {
        let pid = jump_preflight(ctx)?;
        #[cfg(test)]
        {
            if let Some(err) = self
                .test_ax_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(err);
            }
        }
        #[cfg(target_os = "macos")]
        {
            crate::editor_ax::restore_selection(file, range, pid)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (file, range, pid);
            Err(EDITOR_NOT_CONNECTED.into())
        }
    }

    fn apply_edit(
        &self,
        proposal: &EditProposal,
        ctx: JumpContext,
    ) -> Result<ApplyResult, String> {
        let pid = apply_preflight(ctx)?;
        #[cfg(test)]
        {
            if let Some(err) = self
                .test_ax_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(err);
            }
        }
        #[cfg(target_os = "macos")]
        {
            crate::editor_ax::apply_edit(proposal, pid)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (proposal, pid);
            Err(EDITOR_NOT_CONNECTED.into())
        }
    }

    fn undo_last_apply(&self, ctx: JumpContext) -> Result<(), String> {
        let pid = apply_preflight(ctx)?;
        #[cfg(test)]
        {
            if let Some(err) = self
                .test_ax_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(err);
            }
        }
        #[cfg(target_os = "macos")]
        {
            crate::editor_ax::undo_last_apply(pid)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = pid;
            Err(EDITOR_NOT_CONNECTED.into())
        }
    }
}

/// Successful recording-bridge apply (line-local UTF-8 span of `after`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingApplied {
    pub proposal: EditProposal,
    pub start: usize,
    pub end: usize,
}

/// Recording bridge for behavior tests and headless show-line / apply snaps.
#[derive(Debug)]
pub struct RecordingEditorBridge {
    pub jumps: Mutex<Vec<JumpResult>>,
    pub restores: Mutex<Vec<SelectionRange>>,
    pub caret: Mutex<SelectionRange>,
    /// When set, jump/restore/apply require the request file to match.
    pub open_file: Mutex<Option<String>>,
    /// When true, refuse like missing Accessibility (after preflight).
    pub needs_accessibility: Mutex<bool>,
    /// When true, jump succeeds but reports `scrolled: false`.
    pub fail_scroll: Mutex<bool>,
    /// Synthetic line buffer keyed by 1-based line number (apply/undo).
    pub lines: Mutex<std::collections::BTreeMap<u32, String>>,
    pub last_applied: Mutex<Option<RecordingApplied>>,
}

impl Default for RecordingEditorBridge {
    fn default() -> Self {
        Self::new(1)
    }
}

impl RecordingEditorBridge {
    pub fn new(initial_line: u32) -> Self {
        let location = offset_for_line_approx(initial_line);
        Self {
            jumps: Mutex::new(Vec::new()),
            restores: Mutex::new(Vec::new()),
            caret: Mutex::new(SelectionRange {
                location,
                length: 0,
            }),
            open_file: Mutex::new(None),
            needs_accessibility: Mutex::new(false),
            fail_scroll: Mutex::new(false),
            lines: Mutex::new(std::collections::BTreeMap::new()),
            last_applied: Mutex::new(None),
        }
    }

    pub fn with_open_file(self, file: impl Into<String>) -> Self {
        *self
            .open_file
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(file.into());
        self
    }

    /// Seed a line's buffer text (behavior tests + headless Applied scene).
    pub fn with_line(self, line: u32, text: impl Into<String>) -> Self {
        self.lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(line, text.into());
        self
    }

    fn ensure_file(&self, file: &str) -> Result<(), String> {
        let open = self
            .open_file
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(open) = open
            && !file_matches_window(file, Some(&open), Some(&open))
        {
            return Err(FILE_NOT_OPEN.into());
        }
        Ok(())
    }

    fn ensure_ax(&self) -> Result<(), String> {
        if *self
            .needs_accessibility
            .lock()
            .unwrap_or_else(|e| e.into_inner())
        {
            return Err(needs_accessibility_copy().into());
        }
        Ok(())
    }
}

fn needs_accessibility_copy() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        crate::editor_ax::NEEDS_ACCESSIBILITY
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Needs Accessibility — turn on Sherpa in Privacy & Security › Accessibility, then retry Show line."
    }
}

fn offset_for_line_approx(line: u32) -> i64 {
    // Synthetic buffer: one char + newline per prior line.
    i64::from(line.saturating_sub(1)) * 2
}

fn line_from_offset_approx(offset: i64) -> u32 {
    ((offset.max(0) / 2) as u32).saturating_add(1)
}

impl EditorBridge for RecordingEditorBridge {
    fn jump_to_line(
        &self,
        file: &str,
        line: u32,
        ctx: JumpContext,
    ) -> Result<JumpResult, String> {
        let pid = jump_preflight(ctx)?;
        self.ensure_ax()?;
        self.ensure_file(file)?;
        let mut caret = self.caret.lock().unwrap_or_else(|e| e.into_inner());
        let was_range = *caret;
        let was_line = line_from_offset_approx(was_range.location);
        caret.location = offset_for_line_approx(line);
        caret.length = 0; // collapsed caret
        let scrolled = !*self
            .fail_scroll
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let result = JumpResult {
            file: file.to_string(),
            line,
            was_line: Some(was_line),
            was_range: Some(was_range),
            editor_pid: Some(pid),
            scrolled,
        };
        self.jumps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(result.clone());
        Ok(result)
    }

    fn restore_selection(
        &self,
        file: &str,
        range: SelectionRange,
        ctx: JumpContext,
    ) -> Result<(), String> {
        let _pid = jump_preflight(ctx)?;
        self.ensure_ax()?;
        self.ensure_file(file)?;
        *self.caret.lock().unwrap_or_else(|e| e.into_inner()) = range;
        self.restores
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(range);
        Ok(())
    }

    fn apply_edit(
        &self,
        proposal: &EditProposal,
        ctx: JumpContext,
    ) -> Result<ApplyResult, String> {
        apply_preflight(ctx)?;
        self.ensure_ax()?;
        self.ensure_file(&proposal.file)?;
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        let current = lines
            .entry(proposal.line)
            .or_insert_with(|| proposal.before.clone())
            .clone();
        let (rel_start, rel_end) = crate::edit_splice::resolve_replace_span(&current, &proposal.before)
            .map_err(|e| e.as_notice().to_string())?;
        if !crate::edit_splice::span_eq(&current, rel_start, rel_end, &proposal.before) {
            return Err(BUFFER_MISMATCH.into());
        }
        let Some(new_line) =
            crate::edit_splice::splice_replace(&current, rel_start, rel_end, &proposal.after)
        else {
            return Err(BUFFER_MISMATCH.into());
        };
        let after_end = rel_start + proposal.after.len();
        if !crate::edit_splice::span_eq(&new_line, rel_start, after_end, &proposal.after) {
            return Err(crate::edit_splice::EDIT_NOT_KEPT.into());
        }
        lines.insert(proposal.line, new_line);
        *self
            .last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(RecordingApplied {
            proposal: proposal.clone(),
            start: rel_start,
            end: after_end,
        });
        Ok(ApplyResult {
            file: proposal.file.clone(),
            line: proposal.line,
            applied: true,
            note: format!("Applied to line {}", proposal.line),
        })
    }

    fn undo_last_apply(&self, ctx: JumpContext) -> Result<(), String> {
        apply_preflight(ctx)?;
        self.ensure_ax()?;
        let Some(applied) = self
            .last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        else {
            return Err(NOTHING_TO_UNDO.into());
        };
        self.ensure_file(&applied.proposal.file)?;
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        let Some(current) = lines.get(&applied.proposal.line).cloned() else {
            *self
                .last_applied
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(applied);
            return Err(UNDO_BUFFER_CHANGED.into());
        };
        match crate::edit_splice::undo_span(
            &current,
            applied.start,
            applied.end,
            &applied.proposal.before,
            &applied.proposal.after,
        ) {
            Ok((new_line, ..)) => {
                lines.insert(applied.proposal.line, new_line);
                Ok(())
            }
            Err(err) => {
                *self
                    .last_applied
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = Some(applied);
                Err(err)
            }
        }
    }
}

static LIVE: OnceLock<LiveEditorBridge> = OnceLock::new();
static OVERRIDE: Mutex<Option<&'static dyn EditorBridge>> = Mutex::new(None);

/// Process-wide editor bridge (AX jumps + Allow/Undo).
pub fn bridge() -> &'static dyn EditorBridge {
    if let Ok(guard) = OVERRIDE.lock()
        && let Some(over) = *guard
    {
        return over;
    }
    LIVE.get_or_init(LiveEditorBridge::new)
}

/// Install a `'static` bridge for headless scenes / tests. Pass `None` to clear.
pub fn set_bridge_override(bridge: Option<&'static dyn EditorBridge>) {
    if let Ok(mut guard) = OVERRIDE.lock() {
        *guard = bridge;
    }
}

/// Whether a notice means the person must grant Accessibility (amber UI).
pub fn notice_needs_accessibility(notice: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        notice == crate::editor_ax::NEEDS_ACCESSIBILITY
            || notice.to_ascii_lowercase().contains("needs accessibility")
    }
    #[cfg(not(target_os = "macos"))]
    {
        notice.to_ascii_lowercase().contains("needs accessibility")
    }
}

/// Parse `file:line` refs like `day07.ml:8` from free text.
pub fn parse_line_ref(text: &str) -> Option<(String, u32)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' && i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            let mut line_end = i + 1;
            while line_end < bytes.len() && bytes[line_end].is_ascii_digit() {
                line_end += 1;
            }
            if line_end > i + 1 {
                let line: u32 = text[i + 1..line_end].parse().ok()?;
                if line == 0 {
                    i += 1;
                    continue;
                }
                let mut start = i;
                while start > 0 {
                    let c = bytes[start - 1];
                    if c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-' || c == b'/'
                    {
                        start -= 1;
                    } else {
                        break;
                    }
                }
                let file = text[start..i].trim();
                if !file.is_empty() && file.contains('.') {
                    return Some((file.to_string(), line));
                }
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_line_ref_finds_file_and_line() {
        assert_eq!(
            parse_line_ref("Look at day07.ml:8 in compare_hands"),
            Some(("day07.ml".into(), 8))
        );
    }

    #[test]
    fn file_match_percent_decoded_axdocument() {
        assert!(file_matches_window(
            "my file.ml",
            Some("file:///Users/z/proj/my%20file.ml"),
            None
        ));
        assert!(file_matches_window(
            "my%20file.ml",
            Some("file:///Users/z/proj/my%20file.ml"),
            None
        ));
        assert!(!file_matches_window(
            "my file.ml",
            Some("file:///Users/z/proj/my%20file.mli"),
            Some("my file.ml — title")
        ));
    }

    #[test]
    fn file_match_document_alone_rejects_ml_vs_mli() {
        // AXDocument present → title must not rescue a basename mismatch.
        assert!(!file_matches_window(
            "day07.ml",
            Some("file:///Users/z/proj/day07.mli"),
            Some("day07.ml — Advent")
        ));
        assert!(!file_matches_window(
            "day07.ml",
            Some("file:///Users/z/proj/day07.mli"),
            Some("day07.mli — Advent")
        ));
        assert!(file_matches_window(
            "day07.ml",
            Some("file:///Users/z/proj/day07.ml"),
            Some("day07.mli — lying title")
        ));
    }

    #[test]
    fn file_match_document_rejects_main_vs_domain() {
        assert!(!file_matches_window(
            "main.rs",
            Some("file:///Users/z/proj/src/domain.rs"),
            Some("main.rs — Cursor")
        ));
        assert!(file_matches_window(
            "main.rs",
            Some("file:///Users/z/proj/src/main.rs"),
            None
        ));
        assert!(file_matches_window(
            "src/main.rs",
            Some("file:///Users/z/proj/src/main.rs"),
            None
        ));
        assert!(!file_matches_window(
            "src/main.rs",
            Some("file:///Users/z/proj/src/domain.rs"),
            None
        ));
    }

    #[test]
    fn file_match_title_token_only_without_document() {
        assert!(file_matches_window(
            "day07.ml",
            None,
            Some("day07.ml — Advent of Code")
        ));
        assert!(!file_matches_window(
            "day07.ml",
            None,
            Some("day07.mli — Advent of Code")
        ));
        assert!(!file_matches_window(
            "main.rs",
            None,
            Some("domain.rs — Cursor")
        ));
        assert!(file_matches_window(
            "main.rs",
            None,
            Some("src/main.rs — Cursor")
        ));
        // Empty / whitespace document is treated as absent → title path.
        assert!(!file_matches_window(
            "day07.ml",
            Some("   "),
            Some("day07.mli — tab")
        ));
    }

    #[test]
    fn stub_jump_is_honestly_disconnected() {
        let b = StubEditorBridge::new();
        let Err(err) = b.jump_to_line("day07.ml", 8, JumpContext::new(false, Some(1))) else {
            panic!("stub must refuse jump");
        };
        assert_eq!(err, EDITOR_NOT_CONNECTED);
    }

    #[test]
    fn live_preflight_paused_and_missing_editor() {
        let b = LiveEditorBridge::new();
        let Err(paused) = b.jump_to_line("day07.ml", 8, JumpContext::new(true, Some(42))) else {
            panic!("paused must refuse");
        };
        assert_eq!(paused, PAUSED_NO_JUMP);
        assert!(!paused.to_ascii_lowercase().contains("moved"));

        let Err(no_ed) = b.jump_to_line("day07.ml", 8, JumpContext::new(false, None)) else {
            panic!("missing pid must refuse");
        };
        assert_eq!(no_ed, NO_EDITOR);
        assert!(!no_ed.to_ascii_lowercase().contains("moved"));
    }

    #[test]
    fn live_test_ax_error_after_preflight() {
        let b = LiveEditorBridge::new();
        *b.test_ax_error.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(FILE_NOT_OPEN.into());
        let Err(err) = b.jump_to_line("day07.ml", 8, JumpContext::new(false, Some(7))) else {
            panic!("must surface ax error");
        };
        assert_eq!(err, FILE_NOT_OPEN);
        assert!(!err.to_ascii_lowercase().contains("moved"));
    }

    #[test]
    fn recording_file_mismatch_does_not_move() {
        let b = RecordingEditorBridge::new(13).with_open_file("other.rs");
        let Err(err) = b.jump_to_line("day07.ml", 8, JumpContext::new(false, Some(9))) else {
            panic!("mismatch must fail");
        };
        assert_eq!(err, FILE_NOT_OPEN);
        assert!(
            b.jumps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        );
        let caret = *b.caret.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(caret.location, offset_for_line_approx(13));
        assert_eq!(caret.length, 0);
    }

    #[test]
    fn recording_jump_uses_collapsed_caret_and_restore() {
        let b = RecordingEditorBridge::new(13).with_open_file("day07.ml");
        let Ok(jump) = b.jump_to_line("day07.ml", 8, JumpContext::new(false, Some(3))) else {
            panic!("jump");
        };
        assert_eq!(jump.was_line, Some(13));
        assert_eq!(
            b.caret.lock().unwrap_or_else(|e| e.into_inner()).length,
            0
        );
        let Some(range) = jump.was_range else {
            panic!("was_range");
        };
        if let Err(err) = b.restore_selection("day07.ml", range, JumpContext::new(false, Some(3)))
        {
            panic!("restore: {err}");
        }
        assert_eq!(
            *b.caret.lock().unwrap_or_else(|e| e.into_inner()),
            range
        );
    }

    #[test]
    fn stub_apply_never_claims_buffer_write() {
        let b = StubEditorBridge::new();
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "Return compare s1 s2.".into(),
            scope: "edits line 8 only".into(),
            before: "if s1 <> s2 then b1".into(),
            after: "if s1 <> s2 then compare s1 s2".into(),
        };
        let Ok(result) = b.apply_edit(&proposal, JumpContext::new(false, Some(1))) else {
            panic!("apply_edit should return Ok with applied:false");
        };
        assert!(!result.applied);
        assert!(!result.note.to_ascii_lowercase().starts_with("applied to"));
        assert!(b.last_applied().is_none());
        assert_eq!(b.last_allowed().as_ref(), Some(&proposal));
        assert!(b.undo_last_apply(JumpContext::new(false, Some(1))).is_err(), "undo without apply must fail");
    }

    #[test]
    fn apply_panic_notice_does_not_claim_unchanged_buffer() {
        // Worker may have written before unwind — same honesty as UNEXPECTED_EDIT / Undo panic.
        assert!(
            !APPLY_PANIC.to_ascii_lowercase().contains("nothing was changed"),
            "APPLY_PANIC must not claim the buffer is unchanged: {APPLY_PANIC}"
        );
        assert!(
            APPLY_PANIC.contains("Check the file before retrying"),
            "APPLY_PANIC should steer the user to inspect the file: {APPLY_PANIC}"
        );
        assert_eq!(
            UNDO_PANIC,
            "Undo failed unexpectedly. Check the file before retrying."
        );
    }
}
