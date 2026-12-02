//! Design-r3 interactions: Show line / Back, write-with-permission, hold-to-talk,
//! interrupt tag menu, and real shortcuts. Pure view-models + state machines live here
//! so tests don't snapshot UI strings — and never claim work the editor/voice didn't do.

use crate::attention::ScreenRect;
use crate::editor_bridge::{self, EditProposal, JumpContext, JumpResult};
use crate::prefs::{InputModality, InterruptLevel};

/// Env flag for a labelled voice **demo** UI. Never on in production packaging;
/// demo release never queues an Ask.
pub const VOICE_DEMO_ENV: &str = "SHERPA_VOICE_DEMO";

/// Why the open Sherpa card spoke (drives the tag + interrupt menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakTag {
    Answer,
    /// Proactive nudge comments (tag menu).
    #[allow(dead_code)]
    Nudge,
    Mistake,
    /// Reserved for edit-request chrome (menu not offered).
    #[allow(dead_code)]
    EditRequest,
}

impl SpeakTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Answer => "Answer",
            Self::Nudge => "Nudge",
            Self::Mistake => "Mistake",
            Self::EditRequest => "Edit request",
        }
    }

    /// Spec shows a tag menu on comment tags (not on Edit request).
    pub fn offers_interrupt_menu(self) -> bool {
        !matches!(self, Self::EditRequest)
    }
}

/// Focused open card on the portrait (latest Sherpa turn chrome).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenCard {
    Comment {
        body: String,
        tag: SpeakTag,
        line_ref: Option<(String, u32)>,
        has_attention: bool,
    },
    EditRequest {
        proposal: EditProposal,
        /// Honest status after Allow when the buffer was not written.
        allow_note: Option<String>,
    },
    /// Only after a bridge returns `applied: true`.
    Applied {
        line: u32,
        file: String,
        note: String,
    },
}

/// Hold-to-talk composer projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerMode {
    Typing {
        show_hold_hint: bool,
        hold_hint: String,
    },
    /// Labelled demo listening only (`SHERPA_VOICE_DEMO=1`). Never sends on release.
    DemoListening {
        heard: String,
    },
}

/// What happens when Right ⌥ is released.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenRelease {
    /// No Ask — empty, blocked, or production without STT.
    Nothing,
    /// Demo UI preview. Callers **must not** `queue_ask`.
    DemoPreview { heard: String },
}

/// Portrait interaction state layered on the shell.
#[derive(Debug, Clone, Default)]
pub struct InteractionState {
    pub open: Option<OpenCard>,
    pub interrupt_menu_open: bool,
    pub listening: bool,
    pub heard: String,
    /// Demo-only progressive preview text (never sent as Ask).
    pub demo_preview: bool,
    /// After a **real** Show line jump: prior caret for Back.
    pub jump_back: Option<JumpResult>,
    pub jump_notice: Option<String>,
    /// Last ring rect for re-show (desktop points). Ring re-show is real; cursor jump may not be.
    pub last_ring: Option<ScreenRect>,
    /// Transient composer/voice notice (honest “not connected”).
    pub voice_notice: Option<String>,
}

impl InteractionState {
    pub fn from_history_tail(body: &str, has_attention: bool, tag: SpeakTag) -> Self {
        let line_ref = editor_bridge::parse_line_ref(body);
        Self {
            open: Some(OpenCard::Comment {
                body: body.to_string(),
                tag,
                line_ref,
                has_attention,
            }),
            ..Self::default()
        }
    }

    pub fn dismiss_open(&mut self) {
        self.open = None;
        self.interrupt_menu_open = false;
        self.jump_back = None;
        self.jump_notice = None;
        // Keep last_ring so a later Show line can still re-show the ring if needed.
    }
}

/// True only when `SHERPA_VOICE_DEMO=1` (labelled demo; never production default).
pub fn voice_demo_enabled() -> bool {
    std::env::var(VOICE_DEMO_ENV)
        .ok()
        .map(|v| {
            let t = v.trim();
            t == "1" || t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("yes")
        })
        .unwrap_or(false)
}

/// Whether the hold gesture is armed from Input modality.
pub fn hold_to_talk_enabled(modality: InputModality) -> bool {
    matches!(modality, InputModality::VoiceAndTyping)
}

pub fn composer_mode(modality: InputModality, state: &InteractionState) -> ComposerMode {
    if state.listening && state.demo_preview && hold_to_talk_enabled(modality) {
        // Demo label is required honesty; UI prefixes "Demo:" and never sends on release.
        ComposerMode::DemoListening {
            heard: if state.heard.is_empty() {
                "listening…".into()
            } else {
                state.heard.clone()
            },
        }
    } else {
        let demo = voice_demo_enabled();
        ComposerMode::Typing {
            show_hold_hint: hold_to_talk_enabled(modality),
            hold_hint: if !hold_to_talk_enabled(modality) {
                String::new()
            } else if demo {
                "Hold Right ⌥ (demo — never sends)".into()
            } else {
                "Hold Right ⌥ — voice not connected yet".into()
            },
        }
    }
}

/// Begin hold-to-talk. Production without STT: honest notice, no fake transcript, no send path.
/// When `demo` is true (only via [`voice_demo_enabled`] in production): labelled listening that never sends.
pub fn begin_hold(
    state: &mut InteractionState,
    modality: InputModality,
    paused: bool,
    outbound_blocked: bool,
    demo: bool,
) -> bool {
    if !hold_to_talk_enabled(modality) {
        return end_hold_ui(state);
    }
    if paused || outbound_blocked {
        state.listening = false;
        state.heard.clear();
        state.demo_preview = false;
        state.voice_notice = Some(if paused {
            "Unpause to use hold-to-talk.".into()
        } else {
            "Hold-to-talk is blocked while capture is gated.".into()
        });
        return true;
    }
    if demo {
        state.listening = true;
        state.demo_preview = true;
        state.heard = String::new();
        state.voice_notice = Some("Voice demo — preview only; release does not Ask Sherpa.".into());
        return true;
    }
    // Production: no on-device STT yet — do not invent words or arm a send path.
    state.listening = false;
    state.demo_preview = false;
    state.heard.clear();
    state.voice_notice = Some("Voice input not connected yet. Typing still works.".into());
    true
}

fn end_hold_ui(state: &mut InteractionState) -> bool {
    if state.listening || state.voice_notice.is_some() || !state.heard.is_empty() {
        state.listening = false;
        state.demo_preview = false;
        state.heard.clear();
        true
    } else {
        false
    }
}

/// Release hold. Never returns a string to send as Ask (no STT; demo never sends).
pub fn finish_listening(state: &mut InteractionState) -> ListenRelease {
    let was_demo = state.demo_preview && state.listening;
    let heard = state.heard.trim().to_string();
    state.listening = false;
    state.demo_preview = false;
    state.heard.clear();
    if was_demo && !heard.is_empty() {
        ListenRelease::DemoPreview { heard }
    } else {
        ListenRelease::Nothing
    }
}

/// Demo-only progressive preview while held. No-op outside demo listening.
pub fn demo_hear_progress(state: &mut InteractionState, tick: u32) {
    if !state.listening || !state.demo_preview {
        return;
    }
    const PHRASE: &str = "Sort by a custom comparison";
    let chars = PHRASE.chars().count();
    let n = ((tick as usize) % (chars + 1)).max(1);
    state.heard = PHRASE.chars().take(n).collect();
}

/// Whether release may queue an Ask. Always false until real STT exists.
pub fn may_send_heard_as_ask(release: &ListenRelease) -> bool {
    match release {
        ListenRelease::Nothing | ListenRelease::DemoPreview { .. } => false,
    }
}

/// True when Show line should be offered (never a silent no-op).
pub fn open_has_line(open: Option<&OpenCard>) -> bool {
    matches!(
        open,
        Some(OpenCard::Comment {
            line_ref: Some(_),
            ..
        }) | Some(OpenCard::EditRequest { .. })
    )
}

pub fn show_line(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let (file, line) = match state.open.as_ref() {
        Some(OpenCard::Comment {
            line_ref: Some((f, l)),
            ..
        }) => (f.clone(), *l),
        Some(OpenCard::EditRequest { proposal, .. }) => (proposal.file.clone(), proposal.line),
        // No line attached — hide/disable path; never fabricate success.
        _ => return None,
    };
    match bridge.jump_to_line(&file, line, ctx) {
        Ok(jump) => {
            let notice = if jump.scrolled {
                match jump.was_line {
                    Some(was) => {
                        format!("Cursor moved to line {line} (was line {was})")
                    }
                    None => format!("Cursor moved to line {line}"),
                }
            } else {
                // Caret moved, but don't claim the line is on screen.
                format!(
                    "Moved the caret to line {line}, but couldn't scroll it into view."
                )
            };
            state.jump_back = Some(jump);
            state.jump_notice = Some(notice.clone());
            Some(notice)
        }
        Err(err) => {
            // Keep any ring re-show separate; never claim the caret moved.
            state.jump_back = None;
            let notice = err;
            state.jump_notice = Some(notice.clone());
            Some(notice)
        }
    }
}

pub fn back_from_jump(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let jump = state.jump_back.as_ref()?.clone();
    let was = jump.was_line?;
    let range = jump.was_range?;
    // Prefer the pid from the original jump; fall back to current context.
    let ctx = JumpContext {
        paused: ctx.paused,
        editor_pid: jump.editor_pid.or(ctx.editor_pid),
    };
    match bridge.restore_selection(&jump.file, range, ctx) {
        Ok(()) => {
            state.jump_back = None;
            let notice = format!("Back to line {was}");
            state.jump_notice = Some(notice.clone());
            Some(notice)
        }
        Err(err) => {
            state.jump_notice = Some(err.clone());
            Some(err)
        }
    }
}

pub fn allow_edit(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let OpenCard::EditRequest { proposal, .. } = state.open.clone()? else {
        return None;
    };
    match bridge.apply_edit(&proposal, ctx) {
        Ok(result) if result.applied => {
            let note = format!("Applied to line {}", result.line);
            state.open = Some(OpenCard::Applied {
                line: result.line,
                file: result.file,
                note: note.clone(),
            });
            Some(note)
        }
        Ok(result) => {
            // Stay on the edit request — do not show Applied.
            state.open = Some(OpenCard::EditRequest {
                proposal,
                allow_note: Some(result.note.clone()),
            });
            Some(result.note)
        }
        Err(err) => Some(err),
    }
}

pub fn decline_edit(state: &mut InteractionState) -> bool {
    if matches!(state.open, Some(OpenCard::EditRequest { .. })) {
        state.open = None;
        true
    } else {
        false
    }
}

pub fn undo_applied(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    if !matches!(state.open, Some(OpenCard::Applied { .. })) {
        return None;
    }
    match bridge.undo_last_apply(ctx) {
        Ok(()) => {
            state.open = None;
            Some("Undo applied.".into())
        }
        Err(err) => Some(err),
    }
}

pub fn set_interrupt_level(level: InterruptLevel) -> InterruptLevel {
    crate::prefs::update(|p| p.interrupt_level = level).interrupt_level
}

/// Shortcut routing for the open card (real keys — not dashed proposals).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    ShowLine,
    DismissOrDecline,
    Allow,
    None,
}

pub fn shortcut_action(
    enter: bool,
    escape: bool,
    cmd: bool,
    open: Option<&OpenCard>,
) -> ShortcutAction {
    match open {
        Some(OpenCard::EditRequest { .. }) => {
            if cmd && enter {
                ShortcutAction::Allow
            } else if escape {
                ShortcutAction::DismissOrDecline
            } else {
                ShortcutAction::None
            }
        }
        Some(OpenCard::Comment { .. }) => {
            if enter && !cmd && open_has_line(open) {
                ShortcutAction::ShowLine
            } else if escape {
                ShortcutAction::DismissOrDecline
            } else {
                ShortcutAction::None
            }
        }
        Some(OpenCard::Applied { .. }) | None => {
            if escape {
                ShortcutAction::DismissOrDecline
            } else {
                ShortcutAction::None
            }
        }
    }
}

/// Settings → Input copy that reflects modality without claiming STT works.
pub fn input_settings_copy(modality: InputModality) -> (&'static str, &'static str) {
    match modality {
        InputModality::VoiceAndTyping => (
            "Typing always works.",
            "Proposed. Voice is not in the build yet.",
        ),
        InputModality::TypingOnly => (
            "Voice hold-to-talk is off. Typing always works.",
            "Switch to Voice + typing to arm the hold gesture.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_bridge::{RecordingEditorBridge, StubEditorBridge};

    #[test]
    fn typing_only_blocks_hold() {
        let mut state = InteractionState::default();
        assert!(!begin_hold(
            &mut state,
            InputModality::TypingOnly,
            false,
            false,
            false
        ));
        assert!(!state.listening);
        assert!(matches!(
            composer_mode(InputModality::TypingOnly, &state),
            ComposerMode::Typing {
                show_hold_hint: false,
                ..
            }
        ));
    }

    #[test]
    fn production_hold_never_sends_and_stays_honest() {
        let mut state = InteractionState::default();
        assert!(begin_hold(
            &mut state,
            InputModality::VoiceAndTyping,
            false,
            false,
            false
        ));
        assert!(!state.listening);
        assert!(!state.demo_preview);
        assert!(
            state
                .voice_notice
                .as_deref()
                .is_some_and(|n| n.contains("not connected"))
        );
        let release = finish_listening(&mut state);
        assert_eq!(release, ListenRelease::Nothing);
        assert!(!may_send_heard_as_ask(&release));
    }

    #[test]
    fn pause_and_gate_block_hold() {
        let mut state = InteractionState::default();
        assert!(begin_hold(
            &mut state,
            InputModality::VoiceAndTyping,
            true,
            false,
            false
        ));
        assert!(!state.listening);
        assert!(
            state
                .voice_notice
                .as_deref()
                .is_some_and(|n| n.contains("Unpause"))
        );

        let mut gated = InteractionState::default();
        assert!(begin_hold(
            &mut gated,
            InputModality::VoiceAndTyping,
            false,
            true,
            false
        ));
        assert!(!gated.listening);
        assert!(
            gated
                .voice_notice
                .as_deref()
                .is_some_and(|n| n.contains("blocked"))
        );
    }

    #[test]
    fn demo_preview_never_may_send() {
        let mut state = InteractionState::default();
        assert!(begin_hold(
            &mut state,
            InputModality::VoiceAndTyping,
            false,
            false,
            true
        ));
        assert!(state.demo_preview);
        demo_hear_progress(&mut state, 12);
        let release = finish_listening(&mut state);
        assert!(matches!(release, ListenRelease::DemoPreview { .. }));
        assert!(!may_send_heard_as_ask(&release));
    }

    fn ctx(pid: i32) -> JumpContext {
        JumpContext::new(false, Some(pid))
    }

    #[test]
    fn show_line_stub_is_honest_no_was_line() {
        let bridge = StubEditorBridge::new();
        let mut state = InteractionState::from_history_tail(
            "Line 8 returns b1. See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge, ctx(1)) else {
            panic!("show_line should produce a notice");
        };
        assert_eq!(notice, editor_bridge::EDITOR_NOT_CONNECTED);
        assert!(state.jump_back.is_none());
        assert!(!notice.to_ascii_lowercase().contains("moved"));
        assert!(!notice.contains("was line"));
    }

    #[test]
    fn show_line_without_line_ref_is_none_not_success() {
        let bridge = RecordingEditorBridge::new(13);
        let mut state = InteractionState::from_history_tail(
            "No file pointer on this comment.",
            true,
            SpeakTag::Mistake,
        );
        assert!(
            matches!(
                state.open,
                Some(OpenCard::Comment {
                    line_ref: None,
                    ..
                })
            ),
            "fixture must lack a line ref"
        );
        assert!(!open_has_line(state.open.as_ref()));
        assert!(show_line(&mut state, &bridge, ctx(1)).is_none());
        assert!(state.jump_back.is_none());
        assert!(state.jump_notice.is_none());
        assert_eq!(
            shortcut_action(true, false, false, state.open.as_ref()),
            ShortcutAction::None
        );
    }

    #[test]
    fn show_line_file_mismatch_never_claims_moved() {
        let bridge = RecordingEditorBridge::new(13).with_open_file("other.rs");
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge, ctx(9)) else {
            panic!("notice");
        };
        assert!(
            notice.contains("isn't open") || notice == editor_bridge::FILE_NOT_OPEN,
            "{notice}"
        );
        assert!(!notice.to_ascii_lowercase().contains("moved"));
        assert!(state.jump_back.is_none());
        assert!(
            bridge
                .jumps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        );
    }

    #[test]
    fn show_line_ml_vs_mli_open_buffer_never_claims_moved() {
        // AXDocument names .mli while the comment asks for .ml — must not jump.
        let bridge = RecordingEditorBridge::new(13)
            .with_open_file("file:///Users/z/proj/day07.mli");
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge, ctx(9)) else {
            panic!("notice");
        };
        assert_eq!(notice, editor_bridge::FILE_NOT_OPEN);
        assert!(!notice.to_ascii_lowercase().contains("moved"));
        assert!(state.jump_back.is_none());
        assert!(
            bridge
                .jumps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        );
    }

    #[test]
    fn show_line_scroll_failure_is_honest_about_visibility() {
        let bridge = RecordingEditorBridge::new(13).with_open_file("day07.ml");
        *bridge
            .fail_scroll
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = true;
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge, ctx(3)) else {
            panic!("jump");
        };
        assert!(notice.contains("couldn't scroll"));
        assert!(!notice.to_ascii_lowercase().contains("cursor moved"));
        assert_eq!(
            state.jump_back.as_ref().map(|j| j.scrolled),
            Some(false)
        );
        assert!(state.jump_back.is_some(), "Back still offered after caret move");
    }

    #[test]
    fn show_line_paused_and_missing_editor_are_honest() {
        let bridge = RecordingEditorBridge::new(13).with_open_file("day07.ml");
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(paused) = show_line(
            &mut state,
            &bridge,
            JumpContext::new(true, Some(4)),
        ) else {
            panic!("paused");
        };
        assert_eq!(paused, editor_bridge::PAUSED_NO_JUMP);
        assert!(!paused.to_ascii_lowercase().contains("moved"));
        assert!(state.jump_back.is_none());
        assert!(
            bridge
                .jumps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty(),
            "paused must not touch the editor"
        );

        let Some(no_ed) = show_line(&mut state, &bridge, JumpContext::new(false, None)) else {
            panic!("no editor");
        };
        assert_eq!(no_ed, editor_bridge::NO_EDITOR);
        assert!(!no_ed.to_ascii_lowercase().contains("moved"));
    }

    #[test]
    fn show_line_needs_accessibility_is_honest() {
        let bridge = RecordingEditorBridge::new(13).with_open_file("day07.ml");
        *bridge
            .needs_accessibility
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = true;
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge, ctx(2)) else {
            panic!("ax");
        };
        assert!(editor_bridge::notice_needs_accessibility(&notice));
        assert!(!notice.to_ascii_lowercase().contains("moved"));
        assert!(state.jump_back.is_none());
    }

    #[test]
    fn recording_show_line_and_back_restore_prior_range() {
        let bridge = RecordingEditorBridge::new(13).with_open_file("day07.ml");
        let mut state = InteractionState::from_history_tail(
            "See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        assert!(open_has_line(state.open.as_ref()));
        let Some(notice) = show_line(&mut state, &bridge, ctx(3)) else {
            panic!("jump");
        };
        assert!(notice.contains("moved to line 8"));
        assert!(notice.contains("was line 13"));
        let Some(prior) = state.jump_back.as_ref().and_then(|j| j.was_range) else {
            panic!("was_range");
        };
        assert_eq!(
            state.jump_back.as_ref().and_then(|j| j.editor_pid),
            Some(3)
        );
        let Some(back) = back_from_jump(&mut state, &bridge, ctx(3)) else {
            panic!("back");
        };
        assert!(back.contains("13"));
        assert!(
            bridge
                .jumps
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|j| j.line == 8)
        );
        assert_eq!(
            bridge
                .restores
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_slice(),
            &[prior],
            "Back must restore the full prior selection range"
        );
    }

    #[test]
    fn allow_stub_does_not_enter_applied() {
        let bridge = StubEditorBridge::new();
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "Return compare.".into(),
            scope: "edits line 8 only".into(),
            before: "then b1".into(),
            after: "then compare s1 s2".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal: proposal.clone(),
                allow_note: None,
            }),
            ..Default::default()
        };
        let Some(note) = allow_edit(&mut state, &bridge, ctx(1)) else {
            panic!("allow");
        };
        assert!(!note.to_ascii_lowercase().starts_with("applied to"));
        assert!(matches!(
            state.open,
            Some(OpenCard::EditRequest {
                allow_note: Some(_),
                ..
            })
        ));
        assert!(undo_applied(&mut state, &bridge, ctx(1)).is_none());
    }

    #[test]
    fn allow_then_undo_on_recording_bridge() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "if s1 <> s2 then b1");
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal,
                allow_note: None,
            }),
            ..Default::default()
        };
        let Some(note) = allow_edit(&mut state, &bridge, ctx(3)) else {
            panic!("allow");
        };
        assert!(note.starts_with("Applied to line 8"));
        assert!(matches!(state.open, Some(OpenCard::Applied { .. })));
        assert_eq!(
            bridge
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&8)
                .map(String::as_str),
            Some("if s1 <> s2 then compare")
        );
        let Some(undone) = undo_applied(&mut state, &bridge, ctx(3)) else {
            panic!("undo");
        };
        assert!(undone.contains("Undo"));
        assert!(state.open.is_none());
        assert_eq!(
            bridge
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&8)
                .map(String::as_str),
            Some("if s1 <> s2 then b1")
        );
    }

    #[test]
    fn allow_paused_never_writes() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "b1");
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal,
                allow_note: None,
            }),
            ..Default::default()
        };
        let Some(note) = allow_edit(
            &mut state,
            &bridge,
            JumpContext::new(true, Some(3)),
        ) else {
            panic!("paused");
        };
        assert_eq!(note, editor_bridge::PAUSED_NO_APPLY);
        assert!(!note.to_ascii_lowercase().starts_with("applied"));
        assert!(matches!(state.open, Some(OpenCard::EditRequest { .. })));
        assert_eq!(
            bridge
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&8)
                .map(String::as_str),
            Some("b1")
        );
    }

    #[test]
    fn decline_leaves_no_write() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "b1");
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal,
                allow_note: None,
            }),
            ..Default::default()
        };
        assert!(decline_edit(&mut state));
        assert!(state.open.is_none());
        assert!(
            bridge
                .last_applied
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
        );
        assert_eq!(
            bridge
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&8)
                .map(String::as_str),
            Some("b1")
        );
    }

    #[test]
    fn undo_refuses_when_buffer_changed() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "b1");
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal,
                allow_note: None,
            }),
            ..Default::default()
        };
        assert!(allow_edit(&mut state, &bridge, ctx(3)).is_some());
        bridge
            .lines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(8, "someone else edited".into());
        let Some(err) = undo_applied(&mut state, &bridge, ctx(3)) else {
            panic!("undo notice");
        };
        assert_eq!(err, editor_bridge::UNDO_BUFFER_CHANGED);
        assert!(matches!(state.open, Some(OpenCard::Applied { .. })));
    }

    #[test]
    fn interrupt_menu_on_all_comment_tags() {
        assert!(SpeakTag::Mistake.offers_interrupt_menu());
        assert!(SpeakTag::Answer.offers_interrupt_menu());
        assert!(SpeakTag::Nudge.offers_interrupt_menu());
        assert!(!SpeakTag::EditRequest.offers_interrupt_menu());
    }
}
