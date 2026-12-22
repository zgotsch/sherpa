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

    /// Portrait tags are plain labels. Speak-up lives in Settings only.
    pub fn offers_interrupt_menu(self) -> bool {
        false
    }

    /// Label a live comment from why Sherpa spoke.
    pub fn from_speak(situation: &str, attention: bool, asked: bool) -> Self {
        if asked {
            return Self::Answer;
        }
        match situation {
            "stuck" if attention => Self::Mistake,
            "stuck" => Self::Nudge,
            "error" => Self::Mistake,
            _ if attention => Self::Mistake,
            _ => Self::Answer,
        }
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
        before: String,
        after: String,
    },
}

/// Hold-to-talk composer projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerMode {
    Typing {
        show_hold_hint: bool,
        hold_hint: String,
    },
    /// Real on-device listening — composer-only chrome (mock: heard + Release to send).
    Listening {
        heard: String,
    },
    /// Labelled demo listening only (`SHERPA_VOICE_DEMO=1`). Never sends on release.
    DemoListening {
        heard: String,
    },
}

/// What happens when Right ⌥ is released.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenRelease {
    /// No Ask — empty, blocked, paused, or no real speech.
    Nothing,
    /// Demo UI preview. Callers **must not** `queue_ask`.
    DemoPreview { heard: String },
    /// On-device STT produced speech. Callers may `queue_ask` only via [`may_send_heard_as_ask`].
    RealSpeech { heard: String },
}

/// In-flight Allow / Undo while the bridge runs off the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditFlight {
    #[default]
    Idle,
    AllowPending,
    UndoPending,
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
    /// True while a real on-device STT session is active (not demo).
    pub stt_active: bool,
    /// After a **real** Show line jump: prior caret for Back.
    pub jump_back: Option<JumpResult>,
    pub jump_notice: Option<String>,
    /// Last ring rect for re-show (desktop points). Ring re-show is real; cursor jump may not be.
    pub last_ring: Option<ScreenRect>,
    /// Transient composer/voice notice (permission / pause / STT errors).
    pub voice_notice: Option<String>,
    /// Disable Allow/Undo while a bridge write is in flight.
    pub edit_flight: EditFlight,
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

pub fn composer_mode(
    modality: InputModality,
    state: &InteractionState,
    draft_nonempty: bool,
) -> ComposerMode {
    if state.listening && hold_to_talk_enabled(modality) {
        let heard = if state.heard.is_empty() {
            "Listening…".into()
        } else {
            newest_words(&state.heard)
        };
        if state.demo_preview {
            // Demo label is required honesty; UI prefixes "Demo:" and never sends on release.
            return ComposerMode::DemoListening { heard };
        }
        return ComposerMode::Listening { heard };
    }
    let demo = voice_demo_enabled();
    ComposerMode::Typing {
        show_hold_hint: hold_to_talk_enabled(modality) && !draft_nonempty,
        hold_hint: if !hold_to_talk_enabled(modality) {
            String::new()
        } else if demo {
            "Hold Right ⌥ (demo — never sends)".into()
        } else {
            "Hold Right ⌥ to talk".into()
        },
    }
}

/// Begin hold-to-talk UI. Callers start STT separately when this returns
/// [`HoldOutcome::StartStt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoldOutcome {
    /// No UI change (Typing only / already idle).
    Ignored,
    /// Show a notice; do not start STT / listening chrome.
    NoticeOnly,
    /// Arm labelled demo listening (never sends).
    DemoListening,
    /// Start on-device STT; caller must call `stt::start_listening`.
    StartStt,
}

/// Begin hold-to-talk. Respects pause + outbound gate. Demo never arms a send path.
pub fn begin_hold(
    state: &mut InteractionState,
    modality: InputModality,
    paused: bool,
    outbound_blocked: bool,
    demo: bool,
) -> HoldOutcome {
    if !hold_to_talk_enabled(modality) {
        let _ = end_hold_ui(state);
        return HoldOutcome::Ignored;
    }
    if paused || outbound_blocked {
        state.listening = false;
        state.heard.clear();
        state.demo_preview = false;
        state.stt_active = false;
        state.voice_notice = Some(if paused {
            "Resume to use hold-to-talk.".into()
        } else {
            "Hold-to-talk is blocked while capture is gated.".into()
        });
        return HoldOutcome::NoticeOnly;
    }
    if demo {
        state.listening = true;
        state.demo_preview = true;
        state.stt_active = false;
        state.heard = String::new();
        state.voice_notice = Some("Voice demo — preview only; release does not Ask Sherpa.".into());
        return HoldOutcome::DemoListening;
    }
    // Real path: arm listening chrome; caller starts on-device STT.
    state.listening = true;
    state.demo_preview = false;
    state.stt_active = true;
    state.heard.clear();
    state.voice_notice = None;
    HoldOutcome::StartStt
}

/// Roll back listening chrome after STT failed to start (permission / on-device).
pub fn abort_hold_start(state: &mut InteractionState, notice: impl Into<String>) {
    state.listening = false;
    state.demo_preview = false;
    state.stt_active = false;
    state.heard.clear();
    state.voice_notice = Some(notice.into());
}

/// Pause / resign-key / hide: stop on-device STT and clear listening chrome.
///
/// Returns true when a hold was in flight (STT or listening UI). Callers that
/// only stop TTS must also call this — otherwise the mic stays open.
pub fn halt_in_flight_hold(state: &mut InteractionState) -> bool {
    let stt_live = state.stt_active || crate::stt::is_listening();
    let hold_live = state.listening || state.demo_preview || stt_live;
    if stt_live {
        let _ = crate::stt::stop_listening();
    }
    if hold_live {
        // Quiet abort — pause/focus already surface Paused / Idle chrome.
        abort_hold_start(state, "");
        state.voice_notice = None;
    }
    hold_live
}

fn end_hold_ui(state: &mut InteractionState) -> bool {
    if state.listening || state.voice_notice.is_some() || !state.heard.is_empty() {
        state.listening = false;
        state.demo_preview = false;
        state.stt_active = false;
        state.heard.clear();
        true
    } else {
        false
    }
}

/// Apply a partial on-device transcript into the composer.
pub fn set_heard(state: &mut InteractionState, heard: String) {
    if state.listening && state.stt_active {
        state.heard = heard;
    }
}

/// Release hold. Only [`ListenRelease::RealSpeech`] may become an Ask.
pub fn finish_listening(
    state: &mut InteractionState,
    stt_stop: Option<crate::stt::StopResult>,
) -> ListenRelease {
    let was_demo = state.demo_preview && state.listening;
    let was_stt = state.stt_active && state.listening;
    let ui_heard = state.heard.trim().to_string();
    state.listening = false;
    state.demo_preview = false;
    state.stt_active = false;
    state.heard.clear();
    if was_demo && !ui_heard.is_empty() {
        return ListenRelease::DemoPreview { heard: ui_heard };
    }
    if was_stt
        && let Some(stop) = stt_stop
    {
        let heard = stop.transcript.trim().to_string();
        if stop.from_real_speech && !heard.is_empty() {
            return ListenRelease::RealSpeech { heard };
        }
    }
    ListenRelease::Nothing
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

/// Whether release may queue an Ask. True only for non-empty real on-device speech.
pub fn may_send_heard_as_ask(release: &ListenRelease) -> bool {
    matches!(release, ListenRelease::RealSpeech { heard } if !heard.trim().is_empty())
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

/// File/line for Show line — None when the open card has no line (hide path).
pub fn show_line_target(open: Option<&OpenCard>) -> Option<(String, u32)> {
    match open {
        Some(OpenCard::Comment {
            line_ref: Some((f, l)),
            ..
        }) => Some((f.clone(), *l)),
        Some(OpenCard::EditRequest { proposal, .. }) => {
            Some((proposal.file.clone(), proposal.line))
        }
        _ => None,
    }
}

/// Commit a jump result that was produced off the UI thread.
pub fn commit_show_line(
    state: &mut InteractionState,
    line: u32,
    result: Result<editor_bridge::JumpResult, String>,
) -> String {
    match result {
        Ok(jump) => {
            let notice = if jump.scrolled {
                match jump.was_line {
                    Some(was) => {
                        format!("Cursor moved to line {line} (was line {was})")
                    }
                    None => format!("Cursor moved to line {line}"),
                }
            } else {
                format!(
                    "Moved the caret to line {line}, but couldn't scroll it into view."
                )
            };
            state.jump_back = Some(jump);
            state.jump_notice = Some(notice.clone());
            notice
        }
        Err(err) => {
            state.jump_back = None;
            state.jump_notice = Some(err.clone());
            err
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn show_line(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let (file, line) = show_line_target(state.open.as_ref())?;
    let result = bridge.jump_to_line(&file, line, ctx);
    Some(commit_show_line(state, line, result))
}

/// Snapshot needed to restore a prior jump off the UI thread.
pub fn back_jump_snapshot(
    state: &InteractionState,
    ctx: JumpContext,
) -> Option<(String, editor_bridge::SelectionRange, JumpContext, u32)> {
    let jump = state.jump_back.as_ref()?;
    let was = jump.was_line?;
    let range = jump.was_range?;
    let ctx = JumpContext {
        paused: ctx.paused,
        editor_pid: jump.editor_pid.or(ctx.editor_pid),
    };
    Some((jump.file.clone(), range, ctx, was))
}

pub fn commit_back_from_jump(
    state: &mut InteractionState,
    was: u32,
    result: Result<(), String>,
) -> String {
    match result {
        Ok(()) => {
            state.jump_back = None;
            let notice = format!("Back to line {was}");
            state.jump_notice = Some(notice.clone());
            notice
        }
        Err(err) => {
            state.jump_notice = Some(err.clone());
            err
        }
    }
}

pub fn back_from_jump(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let (file, range, ctx, was) = back_jump_snapshot(state, ctx)?;
    let result = bridge.restore_selection(&file, range, ctx);
    Some(commit_back_from_jump(state, was, result))
}

/// Pending Allow proposal snapshot (bridge runs off the UI thread).
pub fn allow_proposal(state: &InteractionState) -> Option<EditProposal> {
    match state.open.as_ref() {
        Some(OpenCard::EditRequest { proposal, .. }) => Some(proposal.clone()),
        _ => None,
    }
}

/// True when Allow may be armed (EditRequest open, nothing in flight).
pub fn allow_is_available(state: &InteractionState) -> bool {
    matches!(state.open, Some(OpenCard::EditRequest { .. }))
        && state.edit_flight == EditFlight::Idle
}

/// Arm Allow and take the proposal. `None` if already in flight or no proposal.
pub fn begin_allow(state: &mut InteractionState) -> Option<EditProposal> {
    if !allow_is_available(state) {
        return None;
    }
    let proposal = allow_proposal(state)?;
    state.edit_flight = EditFlight::AllowPending;
    Some(proposal)
}

/// Apply an Allow bridge result. Returns a **banner** notice only on failure /
/// non-write — success Applied has no strip above the card (card already says it).
pub fn commit_allow_edit(
    state: &mut InteractionState,
    proposal: EditProposal,
    result: Result<editor_bridge::ApplyResult, String>,
) -> Option<String> {
    state.edit_flight = EditFlight::Idle;
    match result {
        Ok(result) if result.applied => {
            let note = format!("Applied to line {}", result.line);
            state.open = Some(OpenCard::Applied {
                line: result.line,
                file: result.file,
                note,
                before: proposal.before.clone(),
                after: proposal.after.clone(),
            });
            // No portrait notice strip — Applied card is the surface.
            state.jump_notice = None;
            None
        }
        Ok(result) => {
            state.open = Some(OpenCard::EditRequest {
                proposal,
                allow_note: Some(result.note.clone()),
            });
            Some(result.note)
        }
        Err(err) => Some(err),
    }
}

pub fn allow_edit(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    let proposal = begin_allow(state)?;
    let result = bridge.apply_edit(&proposal, ctx);
    commit_allow_edit(state, proposal, result)
}

pub fn decline_edit(state: &mut InteractionState) -> bool {
    if state.edit_flight != EditFlight::Idle {
        return false;
    }
    if matches!(state.open, Some(OpenCard::EditRequest { .. })) {
        state.open = None;
        true
    } else {
        false
    }
}

pub fn undo_is_available(state: &InteractionState) -> bool {
    matches!(state.open, Some(OpenCard::Applied { .. }))
        && state.edit_flight == EditFlight::Idle
}

/// Arm Undo. False if already in flight or no Applied card.
pub fn begin_undo(state: &mut InteractionState) -> bool {
    if !undo_is_available(state) {
        return false;
    }
    state.edit_flight = EditFlight::UndoPending;
    true
}

/// Clear a stuck in-flight flag (worker panic / drop guard). Does not change the open card.
pub fn clear_edit_flight(state: &mut InteractionState) {
    state.edit_flight = EditFlight::Idle;
}

pub fn commit_undo_applied(
    state: &mut InteractionState,
    result: Result<(), String>,
) -> Option<String> {
    let was_pending = state.edit_flight == EditFlight::UndoPending;
    state.edit_flight = EditFlight::Idle;
    if !was_pending && !matches!(state.open, Some(OpenCard::Applied { .. })) {
        return None;
    }
    if !matches!(state.open, Some(OpenCard::Applied { .. })) {
        return None;
    }
    match result {
        Ok(()) => {
            state.open = None;
            Some("Edit undone.".into())
        }
        Err(err) => Some(err),
    }
}

pub fn undo_applied(
    state: &mut InteractionState,
    bridge: &dyn editor_bridge::EditorBridge,
    ctx: JumpContext,
) -> Option<String> {
    if !begin_undo(state) {
        return None;
    }
    let result = bridge.undo_last_apply(ctx);
    commit_undo_applied(state, result)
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
    keys: crate::hotkeys::ShortcutKeys,
    open: Option<&OpenCard>,
) -> ShortcutAction {
    crate::hotkeys::shortcut_action(keys, open)
}

/// Keep the newest heard words visible in the listening composer.
/// The "Release to send · esc cancels" hint leaves room for about this many
/// characters; longer transcripts clip from the start so the latest words stay.
pub fn newest_words(heard: &str) -> String {
    const MAX: usize = 20;
    let trimmed = heard.trim();
    let count = trimmed.chars().count();
    if count <= MAX {
        return trimmed.to_string();
    }
    trimmed
        .chars()
        .skip(count - MAX)
        .collect::<String>()
        .trim_start()
        .to_string()
}

/// Cancel an in-flight hold without sending.
pub fn cancel_listening(state: &mut InteractionState) {
    let _ = halt_in_flight_hold(state);
    state.listening = false;
    state.heard.clear();
    state.stt_active = false;
    state.demo_preview = false;
}

/// Settings → Input copy. Hold help is honest about on-device speech.
pub fn input_settings_copy(modality: InputModality) -> (&'static str, &'static str) {
    match modality {
        InputModality::VoiceAndTyping => (
            "Typing always works.",
            "On-device. Stays on this Mac.",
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
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::TypingOnly,
                false,
                false,
                false
            ),
            HoldOutcome::Ignored
        );
        assert!(!state.listening);
        assert!(matches!(
            composer_mode(InputModality::TypingOnly, &state, false),
            ComposerMode::Typing {
                show_hold_hint: false,
                ..
            }
        ));
    }

    #[test]
    fn real_hold_arms_stt_but_empty_stop_does_not_send() {
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        assert!(state.listening);
        assert!(state.stt_active);
        assert!(!state.demo_preview);
        let release = finish_listening(
            &mut state,
            Some(crate::stt::StopResult {
                transcript: String::new(),
                from_real_speech: false,
            }),
        );
        assert_eq!(release, ListenRelease::Nothing);
        assert!(!may_send_heard_as_ask(&release));
    }

    #[test]
    fn real_speech_release_may_send() {
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        set_heard(&mut state, "sort by a custom comparison".into());
        let release = finish_listening(
            &mut state,
            Some(crate::stt::StopResult {
                transcript: "sort by a custom comparison".into(),
                from_real_speech: true,
            }),
        );
        assert_eq!(
            release,
            ListenRelease::RealSpeech {
                heard: "sort by a custom comparison".into()
            }
        );
        assert!(may_send_heard_as_ask(&release));
    }

    #[test]
    fn invented_transcript_without_real_flag_never_sends() {
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        set_heard(&mut state, "fake words".into());
        let release = finish_listening(
            &mut state,
            Some(crate::stt::StopResult {
                transcript: "fake words".into(),
                from_real_speech: false,
            }),
        );
        assert_eq!(release, ListenRelease::Nothing);
        assert!(!may_send_heard_as_ask(&release));
    }

    #[test]
    fn pause_and_gate_block_hold() {
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                true,
                false,
                false
            ),
            HoldOutcome::NoticeOnly
        );
        assert!(!state.listening);
        assert!(
            state
                .voice_notice
                .as_deref()
                .is_some_and(|n| n.contains("Resume"))
        );

        let mut gated = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut gated,
                InputModality::VoiceAndTyping,
                false,
                true,
                false
            ),
            HoldOutcome::NoticeOnly
        );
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
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                true
            ),
            HoldOutcome::DemoListening
        );
        assert!(state.demo_preview);
        demo_hear_progress(&mut state, 12);
        let release = finish_listening(&mut state, None);
        assert!(matches!(release, ListenRelease::DemoPreview { .. }));
        assert!(!may_send_heard_as_ask(&release));
    }

    #[test]
    fn abort_hold_start_clears_listening_chrome() {
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        abort_hold_start(&mut state, "Needs Microphone — allow Sherpa, then hold Right ⌥ again.");
        assert!(!state.listening);
        assert!(!state.stt_active);
        assert!(state.voice_notice.as_deref().is_some_and(|n| n.contains("Microphone")));
    }

    #[test]
    fn pause_halts_in_flight_stt() {
        // Fails if pause only stops TTS and leaves STT / Listening chrome armed.
        crate::stt::install_for_test(Box::new(crate::stt::RecordingStt::new()));
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        assert!(crate::stt::start_listening(Box::new(|_| {})).is_ok());
        assert!(crate::stt::is_listening());
        assert!(state.listening);
        assert!(state.stt_active);

        assert!(halt_in_flight_hold(&mut state));
        assert!(
            !crate::stt::is_listening(),
            "pause must stop STT — mic must not stay open"
        );
        assert!(!state.listening, "Listening chrome must clear on pause");
        assert!(!state.stt_active);
        crate::stt::reset_for_test();
    }

    #[test]
    fn resign_key_halts_in_flight_stt() {
        // Same helper as App::on_focus(false) / hide / deactivate — fails if that path is removed.
        crate::stt::install_for_test(Box::new(crate::stt::RecordingStt::new()));
        let mut state = InteractionState::default();
        assert_eq!(
            begin_hold(
                &mut state,
                InputModality::VoiceAndTyping,
                false,
                false,
                false
            ),
            HoldOutcome::StartStt
        );
        assert!(crate::stt::start_listening(Box::new(|_| {})).is_ok());
        assert!(crate::stt::is_listening());

        assert!(
            halt_in_flight_hold(&mut state),
            "resign-key path must see an in-flight hold"
        );
        assert!(
            !crate::stt::is_listening(),
            "resign-key / deactivate must stop STT (no key-up)"
        );
        assert!(!state.listening);
        assert!(!state.stt_active);
        crate::stt::reset_for_test();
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
            shortcut_action(crate::hotkeys::ShortcutKeys { enter: true, ..Default::default() }, state.open.as_ref()),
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
        // Success Applied: no banner strip — only the card note.
        assert!(allow_edit(&mut state, &bridge, ctx(3)).is_none());
        let Some(OpenCard::Applied { note, .. }) = state.open.clone() else {
            panic!("expected Applied card");
        };
        assert!(note.starts_with("Applied to line 8"));
        let Some(OpenCard::Applied { before, after, .. }) = state.open.clone() else {
            panic!("applied keeps the diff");
        };
        assert!(!before.is_empty());
        assert!(!after.is_empty());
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
        assert_eq!(undone, "Edit undone.");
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
        assert!(allow_edit(&mut state, &bridge, ctx(3)).is_none());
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
    fn allow_refuses_partial_identifier_match() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "let x = ab12");
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "fix".into(),
            scope: "edits line 8 only".into(),
            before: "b1".into(),
            after: "ZZ".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal,
                allow_note: None,
            }),
            ..Default::default()
        };
        let Some(note) = allow_edit(&mut state, &bridge, ctx(3)) else {
            panic!("expected refusal notice");
        };
        assert_eq!(note, editor_bridge::BUFFER_MISMATCH);
        assert!(matches!(state.open, Some(OpenCard::EditRequest { .. })));
        assert_eq!(
            bridge
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&8)
                .map(String::as_str),
            Some("let x = ab12")
        );
    }

    #[test]
    fn allow_refuses_ambiguous_token() {
        let bridge = RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "b1 + b1");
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
            panic!("expected ambiguous notice");
        };
        assert_eq!(note, crate::edit_splice::AMBIGUOUS_EDIT);
        assert!(matches!(state.open, Some(OpenCard::EditRequest { .. })));
    }

    #[test]
    fn interrupt_menu_on_all_comment_tags() {
        assert!(!SpeakTag::Mistake.offers_interrupt_menu());
        assert!(!SpeakTag::Answer.offers_interrupt_menu());
        assert!(!SpeakTag::Nudge.offers_interrupt_menu());
        assert!(!SpeakTag::EditRequest.offers_interrupt_menu());
    }

    #[test]
    fn speak_tag_is_answer_unless_the_comment_is_a_mistake_or_nudge() {
        assert_eq!(SpeakTag::from_speak("exploring", false, true), SpeakTag::Answer);
        assert_eq!(SpeakTag::from_speak("stuck", true, false), SpeakTag::Mistake);
        assert_eq!(SpeakTag::from_speak("stuck", false, false), SpeakTag::Nudge);
        assert_eq!(SpeakTag::from_speak("exploring", false, false), SpeakTag::Answer);
        assert_ne!(SpeakTag::from_speak("focus_change", false, false).label(), "Mistake");
    }

    #[test]
    fn edit_flight_guards_allow_and_undo() {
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
                proposal: proposal.clone(),
                allow_note: None,
            }),
            ..Default::default()
        };
        assert!(allow_is_available(&state));
        assert!(begin_allow(&mut state).is_some());
        assert_eq!(state.edit_flight, EditFlight::AllowPending);
        assert!(!allow_is_available(&state));
        assert!(begin_allow(&mut state).is_none());
        assert!(!decline_edit(&mut state));
        // Commit success → Applied, flight idle.
        assert!(commit_allow_edit(
            &mut state,
            proposal,
            Ok(editor_bridge::ApplyResult {
                file: "day07.ml".into(),
                line: 8,
                applied: true,
                note: "Applied to line 8".into(),
            }),
        )
        .is_none());
        assert_eq!(state.edit_flight, EditFlight::Idle);
        assert!(matches!(state.open, Some(OpenCard::Applied { .. })));
        assert!(undo_is_available(&state));
        assert!(begin_undo(&mut state));
        assert_eq!(state.edit_flight, EditFlight::UndoPending);
        assert!(!undo_is_available(&state));
        assert!(!begin_undo(&mut state));
        let note = commit_undo_applied(&mut state, Ok(()));
        assert_eq!(note.as_deref(), Some("Edit undone."));
        assert_eq!(state.edit_flight, EditFlight::Idle);
        assert!(state.open.is_none());
    }

    #[test]
    fn commit_allow_surfaces_apply_panic_without_claiming_unchanged() {
        let proposal = EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "Return compare s1 s2.".into(),
            scope: "edits line 8 only".into(),
            before: "if s1 <> s2 then b1".into(),
            after: "if s1 <> s2 then compare s1 s2".into(),
        };
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal: proposal.clone(),
                allow_note: None,
            }),
            edit_flight: EditFlight::AllowPending,
            ..Default::default()
        };
        let note = commit_allow_edit(
            &mut state,
            proposal,
            Err(editor_bridge::APPLY_PANIC.into()),
        );
        assert_eq!(note.as_deref(), Some(editor_bridge::APPLY_PANIC));
        assert!(
            !note
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains("nothing was changed"),
        );
        assert_eq!(state.edit_flight, EditFlight::Idle);
        assert!(matches!(state.open, Some(OpenCard::EditRequest { .. })));
    }

    #[test]
    fn clear_edit_flight_rearms_without_touching_card() {
        let mut state = InteractionState {
            open: Some(OpenCard::EditRequest {
                proposal: EditProposal {
                    file: "day07.ml".into(),
                    line: 8,
                    rationale: "fix".into(),
                    scope: "edits line 8 only".into(),
                    before: "b1".into(),
                    after: "compare".into(),
                },
                allow_note: None,
            }),
            edit_flight: EditFlight::AllowPending,
            ..Default::default()
        };
        assert!(!allow_is_available(&state));
        clear_edit_flight(&mut state);
        assert_eq!(state.edit_flight, EditFlight::Idle);
        assert!(allow_is_available(&state));
        assert!(matches!(state.open, Some(OpenCard::EditRequest { .. })));
    }
}
