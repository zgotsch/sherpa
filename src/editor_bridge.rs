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

/// Result of a successful editor cursor jump (real backends only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpResult {
    pub file: String,
    pub line: u32,
    /// Prior caret line when the backend actually read it (for Back).
    pub was_line: Option<u32>,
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

/// Editor-facing operations.
pub trait EditorBridge: Send + Sync {
    fn jump_to_line(&self, file: &str, line: u32) -> Result<JumpResult, String>;
    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String>;
    fn undo_last_apply(&self) -> Result<(), String>;
}

/// Honest stub: refuses jumps and does not write the buffer.
#[derive(Debug, Default)]
pub struct StubEditorBridge {
    /// Last proposal that was Allowed (not applied). Cleared on Decline semantics by UI.
    last_allowed: Mutex<Option<EditProposal>>,
    /// Only set when a future real backend sets `applied: true`.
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
    fn jump_to_line(&self, _file: &str, _line: u32) -> Result<JumpResult, String> {
        Err(EDITOR_NOT_CONNECTED.into())
    }

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String> {
        *self
            .last_allowed
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(proposal.clone());
        // Do not touch last_applied — nothing was written.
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
}

impl LiveEditorBridge {
    pub fn new() -> Self {
        Self {
            apply: StubEditorBridge::new(),
        }
    }
}

impl EditorBridge for LiveEditorBridge {
    fn jump_to_line(&self, file: &str, line: u32) -> Result<JumpResult, String> {
        #[cfg(target_os = "macos")]
        {
            crate::editor_ax::jump_to_line(file, line)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (file, line);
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

/// Test-only bridge that actually records jumps/applies so Undo / Back can be verified.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct RecordingEditorBridge {
    pub jumps: Mutex<Vec<JumpResult>>,
    pub caret: Mutex<u32>,
    last_applied: Mutex<Option<EditProposal>>,
}

#[cfg(test)]
impl RecordingEditorBridge {
    pub fn new(initial_caret: u32) -> Self {
        Self {
            jumps: Mutex::new(Vec::new()),
            caret: Mutex::new(initial_caret),
            last_applied: Mutex::new(None),
        }
    }
}

#[cfg(test)]
impl EditorBridge for RecordingEditorBridge {
    fn jump_to_line(&self, file: &str, line: u32) -> Result<JumpResult, String> {
        let mut caret = self.caret.lock().unwrap_or_else(|e| e.into_inner());
        let was = *caret;
        *caret = line;
        let result = JumpResult {
            file: file.to_string(),
            line,
            was_line: Some(was),
        };
        self.jumps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(result.clone());
        Ok(result)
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

static BRIDGE: OnceLock<LiveEditorBridge> = OnceLock::new();

/// Process-wide editor bridge (AX jumps; Apply stubbed until PR2).
pub fn bridge() -> &'static LiveEditorBridge {
    BRIDGE.get_or_init(LiveEditorBridge::new)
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
    fn stub_jump_is_honestly_disconnected() {
        let b = StubEditorBridge::new();
        let Err(err) = b.jump_to_line("day07.ml", 8) else {
            panic!("stub must refuse jump");
        };
        assert_eq!(err, EDITOR_NOT_CONNECTED);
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

    #[test]
    fn recording_bridge_undo_requires_real_apply() {
        let b = RecordingEditorBridge::new(13);
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let Ok(applied) = b.apply_edit(&proposal) else {
            panic!("record apply");
        };
        assert!(applied.applied);
        assert!(b.undo_last_apply().is_ok());
        assert!(b.undo_last_apply().is_err());
    }

    #[test]
    fn live_apply_still_stubbed() {
        let b = LiveEditorBridge::new();
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let Ok(result) = b.apply_edit(&proposal) else {
            panic!("apply");
        };
        assert!(!result.applied);
    }
}
