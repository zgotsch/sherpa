//! Editor integration seam for Show line jumps and write-with-permission applies.
//!
//! Production jumps go through the macOS Accessibility (AX) seam (`editor_ax`).
//! Apply / Undo stay stubbed until the Apply PR — callers must never claim a
//! buffer write when `applied` is false.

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
pub const EDIT_NOT_APPLIED: &str =
    "Allow recorded. Editor write is not connected yet — nothing was changed in the buffer.";
pub const PAUSED_NO_JUMP: &str = "Unpause Sherpa to use Show line.";
pub const FILE_NOT_OPEN: &str =
    "That file isn't open in the editor. Open it, then Show line.";
pub const NO_EDITOR: &str =
    "No allowlisted editor remembered. Focus VS Code, Zed, or Cursor, then Show line.";

fn strip_file_url(document: &str) -> &str {
    let path = document
        .strip_prefix("file://")
        .or_else(|| document.strip_prefix("file:"))
        .unwrap_or(document);
    path.split('?').next().unwrap_or(path)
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
    let path = strip_file_url(document).trim();
    if path.is_empty() {
        return false;
    }
    let path_norm = path.replace('\\', "/").to_ascii_lowercase();
    let expected_norm = expected.replace('\\', "/").to_ascii_lowercase();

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

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String>;
    fn undo_last_apply(&self) -> Result<(), String>;
}

/// Shared preflight: pause and editor pid. No AX / no claims.
pub fn jump_preflight(ctx: JumpContext) -> Result<i32, String> {
    if ctx.paused {
        return Err(PAUSED_NO_JUMP.into());
    }
    ctx.editor_pid.ok_or_else(|| NO_EDITOR.to_string())
}

/// Honest stub: refuses jumps and does not write the buffer.
#[derive(Debug, Default)]
pub struct StubEditorBridge {
    last_allowed: Mutex<Option<EditProposal>>,
    last_applied: Mutex<Option<EditProposal>>,
}

impl StubEditorBridge {
    pub fn new() -> Self {
        Self {
            last_allowed: Mutex::new(None),
            last_applied: Mutex::new(None),
        }
    }

    #[cfg(test)]
    pub fn last_allowed(&self) -> Option<EditProposal> {
        self.last_allowed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    #[cfg(test)]
    pub fn last_applied(&self) -> Option<EditProposal> {
        self.last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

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

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String> {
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

    fn undo_last_apply(&self) -> Result<(), String> {
        let applied = self
            .last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if applied.is_some() {
            Ok(())
        } else {
            Err("Nothing to undo — no edit was applied to the buffer.".into())
        }
    }
}

/// Production bridge: real AX jumps; Apply still stubbed (hands/ears PR2).
#[derive(Debug, Default)]
pub struct LiveEditorBridge {
    apply: StubEditorBridge,
    /// Test-only: when set, skip AX and return this error after preflight.
    #[cfg(test)]
    pub test_ax_error: Mutex<Option<String>>,
}

impl LiveEditorBridge {
    pub fn new() -> Self {
        Self {
            apply: StubEditorBridge::new(),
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

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String> {
        self.apply.apply_edit(proposal)
    }

    fn undo_last_apply(&self) -> Result<(), String> {
        self.apply.undo_last_apply()
    }
}

/// Recording bridge for behavior tests and headless show-line snaps.
#[derive(Debug)]
pub struct RecordingEditorBridge {
    pub jumps: Mutex<Vec<JumpResult>>,
    pub restores: Mutex<Vec<SelectionRange>>,
    pub caret: Mutex<SelectionRange>,
    /// When set, jump/restore require the request file to match (basename).
    pub open_file: Mutex<Option<String>>,
    /// When true, refuse like missing Accessibility (after preflight).
    pub needs_accessibility: Mutex<bool>,
    /// When true, jump succeeds but reports `scrolled: false`.
    pub fail_scroll: Mutex<bool>,
    last_applied: Mutex<Option<EditProposal>>,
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

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String> {
        *self
            .last_applied
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(proposal.clone());
        Ok(ApplyResult {
            file: proposal.file.clone(),
            line: proposal.line,
            applied: true,
            note: format!("Applied to line {}", proposal.line),
        })
    }

    fn undo_last_apply(&self) -> Result<(), String> {
        let mut slot = self.last_applied.lock().unwrap_or_else(|e| e.into_inner());
        if slot.take().is_some() {
            Ok(())
        } else {
            Err("Nothing to undo.".into())
        }
    }
}

static LIVE: OnceLock<LiveEditorBridge> = OnceLock::new();
static OVERRIDE: Mutex<Option<&'static dyn EditorBridge>> = Mutex::new(None);

/// Process-wide editor bridge (AX jumps; Apply stubbed until PR2).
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
        let Ok(result) = b.apply_edit(&proposal) else {
            panic!("apply_edit should return Ok with applied:false");
        };
        assert!(!result.applied);
        assert!(!result.note.to_ascii_lowercase().starts_with("applied to"));
        assert!(b.last_applied().is_none());
        assert_eq!(b.last_allowed().as_ref(), Some(&proposal));
        assert!(b.undo_last_apply().is_err(), "undo without apply must fail");
    }
}
