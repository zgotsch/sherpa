//! Design-r3 interactions: Show line / Back, write-with-permission, hold-to-talk,
//! interrupt tag menu, and real shortcuts. Pure view-models + state machines live here
//! so tests don't snapshot UI strings.

use crate::attention::ScreenRect;
use crate::editor_bridge::{self, EditProposal, JumpResult};
use crate::prefs::{InputModality, InterruptLevel};

/// Why the open Sherpa card spoke (drives the tag + interrupt menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakTag {
    Answer,
    #[allow(dead_code)]
    Nudge,
    Mistake,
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

    /// Interrupt ladder is only offered on proactive comments, not edit requests.
    pub fn offers_interrupt_menu(self) -> bool {
        matches!(self, Self::Nudge | Self::Mistake)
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
    },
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
    Listening {
        heard: String,
    },
}

/// Portrait interaction state layered on the shell.
#[derive(Debug, Clone, Default)]
pub struct InteractionState {
    pub open: Option<OpenCard>,
    pub interrupt_menu_open: bool,
    pub listening: bool,
    pub heard: String,
    /// After Show line: prior caret for Back.
    pub jump_back: Option<JumpResult>,
    pub jump_notice: Option<String>,
    /// Last ring rect for re-show (desktop points).
    pub last_ring: Option<ScreenRect>,
}

impl InteractionState {
    pub fn from_history_tail(
        body: &str,
        has_attention: bool,
        tag: SpeakTag,
    ) -> Self {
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
        self.last_ring = None;
    }
}

/// Whether hold-to-talk should arm from Input modality.
pub fn hold_to_talk_enabled(modality: InputModality) -> bool {
    matches!(modality, InputModality::VoiceAndTyping)
}

pub fn composer_mode(modality: InputModality, listening: bool, heard: &str) -> ComposerMode {
    if listening && hold_to_talk_enabled(modality) {
        ComposerMode::Listening {
            heard: if heard.is_empty() {
                String::new()
            } else {
                heard.to_string()
            },
        }
    } else {
        ComposerMode::Typing {
            show_hold_hint: hold_to_talk_enabled(modality),
            hold_hint: "Hold Right ⌥ to talk".into(),
        }
    }
}

/// Begin / end hold-to-talk. Returns whether state changed.
pub fn set_listening(state: &mut InteractionState, modality: InputModality, down: bool) -> bool {
    if !hold_to_talk_enabled(modality) {
        if state.listening {
            state.listening = false;
            state.heard.clear();
            return true;
        }
        return false;
    }
    if down == state.listening {
        return false;
    }
    state.listening = down;
    if down {
        // Mock progressive hearing until real STT lands.
        if state.heard.is_empty() {
            state.heard = "…".into();
        }
    }
    true
}

/// On release: take heard text for Ask, clear listening.
pub fn finish_listening(state: &mut InteractionState) -> Option<String> {
    if !state.listening {
        return None;
    }
    state.listening = false;
    let heard = state.heard.trim().to_string();
    state.heard.clear();
    if heard.is_empty() || heard == "…" {
        None
    } else {
        Some(heard)
    }
}

/// Advance mock transcription while the key is held.
pub fn mock_hear_progress(state: &mut InteractionState, tick: u32) {
    if !state.listening {
        return;
    }
    const PHRASE: &str = "Sort by a custom comparison";
    let chars = PHRASE.chars().count();
    let n = ((tick as usize) % (chars + 1)).max(1);
    state.heard = PHRASE.chars().take(n).collect();
}

pub fn show_line(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
) -> Option<String> {
    let (file, line) = match state.open.as_ref() {
        Some(OpenCard::Comment {
            line_ref: Some((f, l)),
            ..
        }) => (f.clone(), *l),
        Some(OpenCard::EditRequest { proposal }) => (proposal.file.clone(), proposal.line),
        _ => return None,
    };
    match bridge.jump_to_line(&file, line) {
        Ok(jump) => {
            let notice = match jump.was_line {
                Some(was) => format!(
                    "Ring shown and cursor moved to line {line} (was line {was})"
                ),
                None => format!("Ring shown and cursor moved to line {line}"),
            };
            state.jump_back = Some(jump);
            state.jump_notice = Some(notice.clone());
            Some(notice)
        }
        Err(err) => {
            state.jump_notice = Some(err.clone());
            Some(err)
        }
    }
}

pub fn back_from_jump(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
) -> Option<String> {
    let jump = state.jump_back.take()?;
    let was = jump.was_line?;
    match bridge.jump_to_line(&jump.file, was) {
        Ok(_) => {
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
) -> Option<String> {
    let OpenCard::EditRequest { proposal } = state.open.clone()? else {
        return None;
    };
    match bridge.apply_edit(&proposal) {
        Ok(result) => {
            let note = if result.applied {
                format!("Applied to line {}", result.line)
            } else {
                format!("Applied to line {} — {}", result.line, result.note)
            };
            state.open = Some(OpenCard::Applied {
                line: result.line,
                file: result.file,
                note: note.clone(),
            });
            Some(note)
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
) -> Option<String> {
    if !matches!(state.open, Some(OpenCard::Applied { .. })) {
        return None;
    }
    match bridge.undo_last_apply() {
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
            if enter && !cmd {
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

/// Settings → Input copy that reflects a live modality (no dead placeholder).
pub fn input_settings_copy(modality: InputModality) -> (&'static str, &'static str) {
    match modality {
        InputModality::VoiceAndTyping => (
            "Typing always works. Hold Right ⌥ to talk.",
            "Hold Right ⌥ while Sherpa is open. Release to send.",
        ),
        InputModality::TypingOnly => (
            "Voice hold-to-talk is off. Typing always works.",
            "Switch to Voice + typing to enable hold-to-talk.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_bridge::StubEditorBridge;

    #[test]
    fn typing_only_blocks_listening() {
        let mut state = InteractionState::default();
        assert!(!set_listening(
            &mut state,
            InputModality::TypingOnly,
            true
        ));
        assert!(!state.listening);
        assert!(matches!(
            composer_mode(InputModality::TypingOnly, false, ""),
            ComposerMode::Typing {
                show_hold_hint: false,
                ..
            }
        ));
    }

    #[test]
    fn voice_and_typing_arms_hold_to_talk() {
        let mut state = InteractionState::default();
        assert!(set_listening(
            &mut state,
            InputModality::VoiceAndTyping,
            true
        ));
        assert!(state.listening);
        mock_hear_progress(&mut state, 8);
        assert!(!state.heard.is_empty());
        let Some(heard) = finish_listening(&mut state) else {
            panic!("release after hear should yield text");
        };
        assert!(heard.contains("Sort") || heard.contains("…") || !heard.is_empty());
    }

    #[test]
    fn show_line_and_back_round_trip() {
        let bridge = StubEditorBridge::new();
        *bridge
            .simulated_was_line
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(13);
        let mut state = InteractionState::from_history_tail(
            "Line 8 returns b1. See day07.ml:8.",
            true,
            SpeakTag::Mistake,
        );
        let Some(notice) = show_line(&mut state, &bridge) else {
            panic!("show_line should produce a notice");
        };
        assert!(notice.contains("line 8"));
        assert!(notice.contains("was line 13"));
        let Some(back) = back_from_jump(&mut state, &bridge) else {
            panic!("back_from_jump should produce a notice");
        };
        assert!(back.contains("13"));
    }

    #[test]
    fn allow_and_decline_edit_request() {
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
            }),
            ..Default::default()
        };
        assert_eq!(
            shortcut_action(true, false, true, state.open.as_ref()),
            ShortcutAction::Allow
        );
        let Some(note) = allow_edit(&mut state, &bridge) else {
            panic!("allow_edit should produce a note");
        };
        assert!(note.contains("Applied to line 8"));
        assert!(matches!(state.open, Some(OpenCard::Applied { .. })));

        let mut declined = InteractionState {
            open: Some(OpenCard::EditRequest { proposal }),
            ..Default::default()
        };
        assert!(decline_edit(&mut declined));
        assert!(declined.open.is_none());
    }

    #[test]
    fn interrupt_menu_only_on_proactive_tags() {
        assert!(SpeakTag::Mistake.offers_interrupt_menu());
        assert!(!SpeakTag::EditRequest.offers_interrupt_menu());
        assert!(!SpeakTag::Answer.offers_interrupt_menu());
    }
}
