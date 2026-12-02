//! Editor integration seam for Show line jumps and write-with-permission applies.
//!
//! Real Accessibility / AX writes land later. Callers go through [`EditorBridge`] so the
//! portrait UI and permission flow stay wired even when the stub only records intent.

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

/// Result of jumping the editor cursor to a target line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpResult {
    pub file: String,
    pub line: u32,
    /// Prior caret line when known (for Back).
    pub was_line: Option<u32>,
}

/// Result of applying an allowed edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyResult {
    pub file: String,
    pub line: u32,
    pub applied: bool,
    /// Human-readable note when the seam stubbed the write.
    pub note: String,
}

/// Editor-facing operations. Production uses [`StubEditorBridge`] until AX lands.
pub trait EditorBridge: Send + Sync {
    fn jump_to_line(&self, file: &str, line: u32) -> Result<JumpResult, String>;
    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String>;
    fn undo_last_apply(&self) -> Result<(), String>;
}

/// Records jumps/applies without touching the focused editor buffer.
#[derive(Debug, Default)]
pub struct StubEditorBridge {
    last_jump: Mutex<Option<JumpResult>>,
    last_apply: Mutex<Option<EditProposal>>,
    /// Simulated prior caret line for Show line → Back demos.
    pub simulated_was_line: Mutex<Option<u32>>,
}

impl StubEditorBridge {
    pub fn new() -> Self {
        Self {
            last_jump: Mutex::new(None),
            last_apply: Mutex::new(None),
            simulated_was_line: Mutex::new(Some(13)),
        }
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub fn last_jump(&self) -> Option<JumpResult> {
        self.last_jump
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    #[cfg(test)]
    pub fn last_apply(&self) -> Option<EditProposal> {
        self.last_apply
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl EditorBridge for StubEditorBridge {
    fn jump_to_line(&self, file: &str, line: u32) -> Result<JumpResult, String> {
        let was = self
            .simulated_was_line
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let result = JumpResult {
            file: file.to_string(),
            line,
            was_line: was,
        };
        *self
            .last_jump
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(result.clone());
        // Remember target as the new "was" for a subsequent Show line.
        *self
            .simulated_was_line
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(line);
        Ok(result)
    }

    fn apply_edit(&self, proposal: &EditProposal) -> Result<ApplyResult, String> {
        *self
            .last_apply
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(proposal.clone());
        Ok(ApplyResult {
            file: proposal.file.clone(),
            line: proposal.line,
            applied: false,
            note: "Editor write seam: Allow recorded; AX apply lands in a follow-up.".into(),
        })
    }

    fn undo_last_apply(&self) -> Result<(), String> {
        let mut slot = self.last_apply.lock().unwrap_or_else(|e| e.into_inner());
        if slot.take().is_some() {
            Ok(())
        } else {
            Err("Nothing to undo.".into())
        }
    }
}

static BRIDGE: OnceLock<StubEditorBridge> = OnceLock::new();

/// Process-wide editor bridge (stub until a real AX backend is installed).
pub fn bridge() -> &'static StubEditorBridge {
    BRIDGE.get_or_init(StubEditorBridge::new)
}

/// Parse `file:line` refs like `day07.ml:8` from free text.
pub fn parse_line_ref(text: &str) -> Option<(String, u32)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':'
            && i > 0
            && bytes[i - 1].is_ascii_alphanumeric()
        {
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
                    if c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-' || c == b'/' {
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
    fn stub_jump_reports_was_line_then_updates() {
        let b = StubEditorBridge::new();
        *b.simulated_was_line
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(13);
        let Ok(jump) = b.jump_to_line("day07.ml", 8) else {
            panic!("jump to line 8 should succeed");
        };
        assert_eq!(jump.line, 8);
        assert_eq!(jump.was_line, Some(13));
        let Ok(back) = b.jump_to_line("day07.ml", 13) else {
            panic!("jump back to line 13 should succeed");
        };
        assert_eq!(back.was_line, Some(8));
    }

    #[test]
    fn stub_apply_records_without_claiming_buffer_write() {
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
            panic!("apply_edit should succeed on stub");
        };
        assert!(!result.applied);
        assert_eq!(b.last_apply().as_ref(), Some(&proposal));
        assert!(
            b.undo_last_apply().is_ok(),
            "undo after apply should succeed"
        );
        assert!(b.last_apply().is_none());
    }
}
