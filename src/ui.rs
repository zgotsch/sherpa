//! Portrait companion UI: pause + Ask Sherpa + conversation history.
//!
//! Features: F1 (launch), F2 (status), F11 (pause).
//! SHE-15: all multi-line copy uses `w_full().wrap()` so it stays inside the
//! portrait width (Sherpa card).
//! SHE-18: single Pause control (no separate Mute).
//! SHE-20/21: Settings lives in its own window; Ask Sherpa force-speaks.
//! Design r3 shell: status + Pause + Settings in the titlebar; one "Your place"
//! row; history as one-liners with “N earlier” collapse and latest Sherpa
//! comment expanded; always-visible Ask composer. No mode chips, timestamps,
//! or route-line spine. Teaching / Reference live in Settings → Coach only.
//! Always-on-top + Appearance live in Settings → Window. TTS / `say` deferred.
//! Agent name is only ever "Sherpa".

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{Color, Cx, El, TextEdit, WindowHandle, col, el, row, text, text_input};

use crate::capture;
use crate::coach::ControlFlags;
use crate::editor_bridge;
use crate::interactions::{self, ComposerMode, InteractionState, OpenCard, SpeakTag};
use crate::overlay::AttentionOverlay;
use crate::prefs::{self, CoachMode, InterruptLevel};
use crate::secrets::{self, ApiKeySource};
use crate::settings::SettingsBridge;
use crate::store::{self, YourPlace};
use crate::tray::StatusTray;

pub const PORTRAIT_SIZE: (f32, f32) = (300.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (260.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (360.0, 900.0);

/// Height of the Rune custom titlebar band (traffic lights + drag).
/// Matches a normal macOS caption strip; Rune centers the lights in this band.
pub const TITLEBAR_H: f32 = 38.0;

/// First-run / empty Sherpa card copy — peer tone, no Decisions jargon.
pub const FIRST_RUN_COPY: &str = "Sherpa. Principal-engineer peer on allowlisted editors. Ask Sherpa — or ask what you're missing.";

/// Idle Sherpa card when history is empty after first run.
pub const IDLE_COPY: &str = "Watching the editor. Ask Sherpa if you want a take.";

pub const ASK_QUEUED: &str = "Looking at the editor…";
pub const ASK_PAUSED: &str = "Unpause to Ask Sherpa.";
pub const ASK_MISSING_KEY: &str = "Add an API key in Settings, then Ask Sherpa.";

/// Composer placeholder (r3).
pub const ASK_PLACEHOLDER: &str = "Ask Sherpa";

/// Quiet ask when Sherpa is not confident about the current goal.
pub const PLACE_ASK: &str = "What are you working on?";

/// Label for the correctable your-place row.
pub const PLACE_LABEL: &str = "Your place";

/// Brief ack after Zach tells Sherpa the goal.
pub const PLACE_GOT_IT: &str = "Got it.";

/// How many prior turns stay visible when history is collapsed.
pub const HISTORY_COLLAPSED_VISIBLE: usize = 3;

/// Backward-compatible alias used by older call sites / tests.
#[allow(dead_code)]
pub const PLACEHOLDER_COMMENT: &str = FIRST_RUN_COPY;

/// v1 place inference from editor context — keep simple, never block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceGuess {
    Inferred(String),
    Unsure,
}

pub use store::HistoryEntry;

/// True when the window title looks like real work context (file/path), not a bare app name.
pub fn title_looks_like_work(title: &str) -> bool {
    let t = title.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("untitled") {
        return false;
    }
    if t.contains('/') || t.contains('\\') {
        return true;
    }
    // Common editor title shapes: `auth.rs — project`, `middleware.ts`
    const EXTS: &[&str] = &[
        ".rs", ".ts", ".tsx", ".js", ".jsx", ".py", ".go", ".swift", ".kt", ".java", ".md",
        ".toml", ".json", ".yml", ".yaml", ".css", ".html",
    ];
    let lower = t.to_ascii_lowercase();
    EXTS.iter().any(|ext| lower.contains(ext))
}

pub fn infer_place_from_context(app: &str, window_title: Option<&str>) -> PlaceGuess {
    match window_title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) if title_looks_like_work(title) => {
            let cleaned = title
                .split(" — ")
                .next()
                .or_else(|| title.split(" - ").next())
                .unwrap_or(title)
                .trim();
            if cleaned.is_empty() || cleaned.eq_ignore_ascii_case(app) {
                PlaceGuess::Unsure
            } else {
                PlaceGuess::Inferred(cleaned.to_string())
            }
        }
        _ => PlaceGuess::Unsure,
    }
}

/// Pull a goal statement out of an Ask draft ("I'm working on auth", etc.).
pub fn extract_place_statement(draft: &str) -> Option<String> {
    let raw = draft.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let prefixes = [
        "i'm working on ",
        "i am working on ",
        "im working on ",
        "working on ",
        "i'm on ",
        "i am on ",
        "my place is ",
        "my goal is ",
        "place: ",
        "goal: ",
    ];
    for prefix in prefixes {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let start = prefix.len();
            let place = raw[start..start + rest.len()].trim();
            if !place.is_empty() {
                return Some(place.to_string());
            }
        }
    }
    None
}

/// Body / meta copy constrained to the portrait column width.
fn wrapped(content: impl Into<String>, font: rune::TextStyle, color: Color) -> El {
    text(content).font(font).color(color).w_full().wrap()
}

fn body_copy(content: impl Into<String>, color: Color) -> El {
    wrapped(content, type_::BODY, color)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyStatus {
    Idle,
    Watching,
    /// Outbound turn in flight — user-facing label is Thinking.
    Sending,
    NeedsPermission,
    /// Settings shows Sherpa on, but `CGPreflightScreenCaptureAccess` is false.
    PermissionMismatch,
    Paused,
}

impl PrivacyStatus {
    fn label(self, app: Option<&str>) -> String {
        match self {
            Self::Idle => "Idle".into(),
            Self::Watching => match app {
                Some(name) => format!("Watching {name}"),
                None => "Watching".into(),
            },
            Self::Sending => match app {
                Some(name) => format!("Thinking · {name}"),
                None => "Thinking".into(),
            },
            Self::NeedsPermission => "Needs Screen Recording".into(),
            Self::PermissionMismatch => "Fix Screen Recording".into(),
            Self::Paused => "Paused".into(),
        }
    }

    pub(crate) fn permission_blocked(self) -> bool {
        matches!(self, Self::NeedsPermission | Self::PermissionMismatch)
    }

    /// Mark key for r3 status glyphs (Listening stays composer-only).
    fn mark_key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Watching => "watching",
            Self::Sending => "thinking",
            Self::Paused => "paused",
            Self::NeedsPermission => "permission",
            Self::PermissionMismatch => "mismatch",
        }
    }
}

/// Who spoke a history turn (derived from body prefix — not stored separately).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistoryWho {
    You,
    Sherpa,
}

impl HistoryWho {
    fn label(self) -> &'static str {
        match self {
            Self::You => "You",
            Self::Sherpa => "Sherpa",
        }
    }
}

pub(crate) fn history_who(entry: &HistoryEntry) -> HistoryWho {
    let body = entry.body.trim_start();
    if body.starts_with("You asked:") || body.starts_with("You said:") {
        HistoryWho::You
    } else {
        HistoryWho::Sherpa
    }
}

pub(crate) fn history_one_liner(entry: &HistoryEntry) -> String {
    let body = entry.body.trim();
    for prefix in ["You asked: ", "You said: "] {
        if let Some(rest) = body.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    body.to_string()
}

/// Portrait thread projection — collapse behavior for tests (not string snapshots).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ThreadViewModel {
    pub earlier_hidden: usize,
    pub one_liners: Vec<(HistoryWho, String)>,
    pub open_sherpa: Option<String>,
    pub open_attention: bool,
    pub empty_copy: Option<&'static str>,
}

pub(crate) fn thread_view_model(
    history: &[HistoryEntry],
    expanded: bool,
    notice: Option<&str>,
    paused: bool,
) -> ThreadViewModel {
    if history.is_empty() {
        let empty = if notice.is_some() {
            None
        } else if paused {
            Some("Paused — no capture or asks.")
        } else {
            Some(IDLE_COPY)
        };
        return ThreadViewModel {
            earlier_hidden: 0,
            one_liners: Vec::new(),
            open_sherpa: None,
            open_attention: false,
            empty_copy: empty,
        };
    }

    let last = history.last();
    let (open_sherpa, open_attention, prior) = match last {
        Some(entry) if history_who(entry) == HistoryWho::Sherpa => (
            Some(history_one_liner(entry)),
            entry.attention,
            &history[..history.len() - 1],
        ),
        _ => (None, false, history),
    };

    let earlier_hidden = if expanded || prior.len() <= HISTORY_COLLAPSED_VISIBLE {
        0
    } else {
        prior.len() - HISTORY_COLLAPSED_VISIBLE
    };
    let start = if expanded {
        0
    } else {
        prior.len().saturating_sub(HISTORY_COLLAPSED_VISIBLE)
    };
    let one_liners = prior[start..]
        .iter()
        .map(|e| (history_who(e), history_one_liner(e)))
        .collect();

    ThreadViewModel {
        earlier_hidden,
        one_liners,
        open_sherpa,
        open_attention,
        empty_copy: None,
    }
}

pub struct State {
    pub paused: bool,
    /// Mirrored from Settings → Window; portrait no longer toggles this.
    pub always_on_top: bool,
    pub privacy: PrivacyStatus,
    /// Transient Sherpa-card notice (queued ask, permission steps, errors).
    pub notice: Option<String>,
    /// Plain conversation history (newest last).
    pub history: Vec<HistoryEntry>,
    /// When true, show all earlier turns (not just the last few).
    pub history_expanded: bool,
    pub mode: CoachMode,
    /// Quiet correctable "your place" line (persisted in SQLite; empty is fine).
    pub place_edit: TextEdit,
    /// Once we asked "What are you working on?" — don't nag.
    pub place_prompted: bool,
    /// User typed/corrected the place line — don't overwrite with inference.
    pub place_user_set: bool,
    pub ask_draft: TextEdit,
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    pub last_frontmost: Option<String>,
    /// Show line / edit request / hold-to-talk / interrupt menu.
    pub ix: InteractionState,
    /// Ring re-show for Show line (set after overlay attach).
    pub attention: Option<AttentionOverlay>,
    pub window: Arc<Mutex<Option<WindowHandle>>>,
    pub flags: Arc<ControlFlags>,
    pub tray: Arc<StatusTray>,
    pub settings: SettingsBridge,
}

impl State {
    pub fn set_notice(&mut self, text: impl Into<String>) {
        self.notice = Some(text.into());
    }

    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    pub fn push_history(
        &mut self,
        context: impl Into<String>,
        body: impl Into<String>,
        attention: bool,
    ) {
        self.notice = None;
        let entry = HistoryEntry {
            context: context.into(),
            body: body.into(),
            attention,
        };
        self.history.push(entry.clone());
        while self.history.len() > store::HISTORY_CAP {
            self.history.remove(0);
        }
        store::append_history(&entry);
        // Open the latest Sherpa turn as the interaction card (asks stay one-liners).
        if !entry.body.starts_with("You asked:") && !entry.body.starts_with("You said:") {
            let tag = if attention {
                SpeakTag::Mistake
            } else {
                SpeakTag::Answer
            };
            self.ix = InteractionState::from_history_tail(&entry.body, attention, tag);
        }
    }

    pub fn offer_edit_request(&mut self, proposal: editor_bridge::EditProposal) {
        self.notice = None;
        self.ix.open = Some(OpenCard::EditRequest {
            proposal,
            allow_note: None,
        });
        self.ix.interrupt_menu_open = false;
    }

    pub fn your_place(&self) -> &str {
        self.place_edit.text.trim()
    }

    fn persist_place(&self) {
        store::save_your_place(&YourPlace {
            place: self.your_place().to_string(),
            user_set: self.place_user_set,
            prompted: self.place_prompted,
        });
    }

    pub fn set_place_from_user(&mut self, place: impl Into<String>) {
        let place = place.into().trim().to_string();
        self.place_edit = TextEdit::new(place);
        self.place_user_set = !self.your_place().is_empty();
        self.place_prompted = true;
        self.persist_place();
    }

    /// Soft-infer or briefly ask. Persists inferred place to SQLite (never blocks).
    pub fn consider_place_from_capture(&mut self, app: &str, window_title: Option<&str>) {
        if self.place_user_set || !self.your_place().is_empty() {
            return;
        }
        match infer_place_from_context(app, window_title) {
            PlaceGuess::Inferred(place) => {
                self.place_edit = TextEdit::new(place);
                self.persist_place();
            }
            PlaceGuess::Unsure if !self.place_prompted => {
                self.place_prompted = true;
                self.persist_place();
                // Quiet peer ask — not a setup wizard.
                if self.notice.is_none() {
                    self.set_notice(PLACE_ASK);
                }
            }
            PlaceGuess::Unsure => {}
        }
    }

    /// Persist the place line after a direct edit (Return on the field).
    pub fn commit_place_edit(&mut self) {
        let trimmed = self.your_place().to_string();
        self.place_edit = TextEdit::new(trimmed);
        self.place_user_set = !self.your_place().is_empty();
        self.place_prompted = true;
        self.persist_place();
    }
}

fn blank_ask_draft() -> TextEdit {
    TextEdit::new("")
}

fn refresh_api_key_presence(s: &mut State) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
}

fn action_chip(label: &str, dark: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(dark);
    el().px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(tok::accent(1, dark).alpha(0.18))
        .border(1.0, tok::accent(1, dark))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn sync_privacy_from_toggles(s: &mut State) {
    s.flags
        .paused
        .store(s.paused, std::sync::atomic::Ordering::Relaxed);
    s.privacy = if s.paused {
        PrivacyStatus::Paused
    } else if s.privacy.permission_blocked() {
        s.privacy
    } else if s.last_frontmost.is_some() {
        PrivacyStatus::Watching
    } else {
        PrivacyStatus::Idle
    };
    s.tray.refresh_menu(s.paused);
}

pub(crate) fn action_show_line(s: &mut State) {
    let ring_reshown = if let Some(ring) = s.ix.last_ring
        && let Some(overlay) = s.attention.as_ref()
    {
        overlay.highlight(ring);
        true
    } else {
        false
    };
    if let Some(notice) = interactions::show_line(&mut s.ix, editor_bridge::bridge()) {
        // Ring re-show is real; cursor jump may honestly report not connected.
        let notice = if ring_reshown
            && notice == editor_bridge::EDITOR_NOT_CONNECTED
        {
            format!("Ring shown. {notice}")
        } else {
            notice
        };
        s.set_notice(notice);
    }
}

pub(crate) fn action_back_from_jump(s: &mut State) {
    if let Some(notice) = interactions::back_from_jump(&mut s.ix, editor_bridge::bridge()) {
        s.set_notice(notice);
    }
}

pub(crate) fn action_dismiss_or_decline(s: &mut State) {
    if interactions::decline_edit(&mut s.ix) {
        s.clear_notice();
        return;
    }
    if let Some(overlay) = s.attention.as_ref() {
        overlay.clear();
    }
    s.ix.dismiss_open();
    s.clear_notice();
}

pub(crate) fn action_allow_edit(s: &mut State) {
    if let Some(note) = interactions::allow_edit(&mut s.ix, editor_bridge::bridge()) {
        s.set_notice(note);
    }
}

pub(crate) fn action_undo_applied(s: &mut State) {
    if let Some(note) = interactions::undo_applied(&mut s.ix, editor_bridge::bridge()) {
        s.set_notice(note);
    }
}

/// Queue Ask Sherpa: place statements update memory; other text reaches the model.
pub(crate) fn queue_ask(s: &mut State) {
    refresh_api_key_presence(s);
    match crate::coach::comment_now_ui_decision(s.paused, s.api_key_present) {
        crate::coach::CommentNowUiDecision::RefusePaused => {
            s.set_notice(ASK_PAUSED);
        }
        crate::coach::CommentNowUiDecision::OpenSettingsMissingKey => {
            s.set_notice(ASK_MISSING_KEY);
            s.settings.open();
        }
        crate::coach::CommentNowUiDecision::QueueForceSpeak => {
            let draft = s.ask_draft.text.trim().to_string();
            if !draft.is_empty() {
                if let Some(place) = extract_place_statement(&draft) {
                    s.set_place_from_user(place);
                    s.push_history(
                        s.last_frontmost.clone().unwrap_or_else(|| "Ask".into()),
                        format!("You said: {draft}"),
                        false,
                    );
                    s.ask_draft = blank_ask_draft();
                    s.flags.set_pending_ask(None);
                    s.set_notice(PLACE_GOT_IT);
                    // Place-only tell — no forced coach turn required.
                    return;
                }
                let context = s.last_frontmost.clone().unwrap_or_else(|| "Ask".into());
                s.push_history(context, format!("You asked: {draft}"), false);
                // Typed question must reach the next coach turn.
                s.flags.set_pending_ask(Some(draft));
                s.ask_draft = blank_ask_draft();
            } else {
                s.flags.set_pending_ask(None);
            }
            s.flags.request_force_speak();
            s.set_notice(ASK_QUEUED);
        }
    }
}

fn status_mark(key: &str, dark: bool) -> El {
    let t = tok::theme(dark);
    let color = match key {
        "watching" | "thinking" => tok::accent(0, dark),
        "permission" | "mismatch" | "listening" => tok::accent(3, dark),
        "idle" => t.text_secondary.alpha(0.7),
        _ => t.text_secondary,
    };
    match key {
        "idle" => el()
            .size(14.0, 14.0)
            .center()
            .child(el().size(7.0, 7.0).radius(999.0).border(1.4, color)),
        "watching" => el()
            .size(14.0, 14.0)
            .center()
            .child(el().size(7.0, 7.0).radius(999.0).fill(color)),
        "thinking" => el().size(14.0, 14.0).center().child(
            el().size(12.0, 12.0)
                .radius(999.0)
                .border(1.2, tok::accent(0, dark).alpha(0.45))
                .center()
                .child(el().size(6.0, 6.0).radius(999.0).fill(color)),
        ),
        "paused" => el().size(14.0, 14.0).center().child(
            row()
                .gap(3.0)
                .center()
                .child(el().size(2.0, 8.0).radius(1.0).fill(color))
                .child(el().size(2.0, 8.0).radius(1.0).fill(color)),
        ),
        "permission" | "mismatch" => el().size(14.0, 14.0).center().child(
            el().size(12.0, 12.0)
                .radius(999.0)
                .fill(color)
                .center()
                .child(text("!").font(type_::LABEL).color(t.bg)),
        ),
        "listening" => el().size(14.0, 14.0).center().child(
            row()
                .gap(2.0)
                .center()
                .child(el().size(2.0, 6.0).radius(1.0).fill(color))
                .child(el().size(2.0, 10.0).radius(1.0).fill(color))
                .child(el().size(2.0, 7.0).radius(1.0).fill(color)),
        ),
        _ => el().size(14.0, 14.0),
    }
}

fn tool_button(label: &str, dark: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(dark);
    el().h(24.0)
        .px(6.0)
        .center()
        .radius(5.0)
        .role("button")
        .label(label)
        .focusable(true)
        .hover(t.hover)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text_secondary))
}

fn titlebar(s: &State, dark: bool, insets_h: f32) -> El {
    let t = tok::theme(dark);
    let label = s.privacy.label(s.last_frontmost.as_deref());
    let mark = s.privacy.mark_key();
    row()
        .w_full()
        .h(insets_h.max(TITLEBAR_H))
        .px(10.0)
        .center_y()
        .gap(6.0)
        .border_sides([0.0, 0.0, 0.5, 0.0], t.card_border.alpha(0.7))
        .window_drag()
        .child(
            row()
                .gap(6.0)
                .center_y()
                .grow(1.0)
                .window_drag()
                .child(status_mark(mark, dark))
                .child(text(label).font(type_::LABEL).color(t.text).max_lines(1)),
        )
        .child(tool_button(
            if s.paused { "Go" } else { "Pause" },
            dark,
            |s| {
                s.paused = !s.paused;
                sync_privacy_from_toggles(s);
                if s.paused {
                    crate::speech::speaker().stop();
                }
            },
        ))
        .child(tool_button("Settings", dark, |s| {
            refresh_api_key_presence(s);
            s.settings.open();
        }))
}

fn place_row(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    row()
        .w_full()
        .h(32.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 0.5, 0.0], t.separator)
        .child(text(PLACE_LABEL).font(type_::LABEL).color(t.text_secondary))
        .child(
            text_input(&s.place_edit, type_::LABEL)
                .key("your-place")
                .single_line()
                .grow(1.0)
                .placeholder("…", t.text_secondary)
                .label(PLACE_LABEL)
                .on_edit(|s: &mut State| &mut s.place_edit)
                .on_submit(|s: &mut State, _tx| {
                    s.commit_place_edit();
                }),
        )
}

fn one_liner_row(who: HistoryWho, text_body: &str, dark: bool) -> El {
    let t = tok::theme(dark);
    let who_color = match who {
        HistoryWho::You => tok::accent(3, dark),
        HistoryWho::Sherpa => tok::accent(0, dark),
    };
    row()
        .w_full()
        .h(30.0)
        .px(14.0)
        .gap(6.0)
        .center_y()
        .child(
            text(who.label())
                .font(type_::LABEL)
                .color(who_color)
                .w(52.0),
        )
        .child(
            text(text_body)
                .font(type_::LABEL)
                .color(t.text_secondary)
                .grow(1.0)
                .max_lines(1),
        )
}

fn thread_panel(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    let vm = thread_view_model(
        &s.history,
        s.history_expanded,
        s.notice.as_deref(),
        s.paused,
    );
    let mut thread = col().w_full().grow(1.0).pt(6.0).pb(4.0);

    if vm.earlier_hidden > 0 {
        let n = vm.earlier_hidden;
        thread = thread.child(
            el().w_full()
                .h(26.0)
                .px(14.0)
                .role("button")
                .label(format!("{n} earlier"))
                .focusable(true)
                .on_press(|s: &mut State| {
                    s.history_expanded = true;
                })
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .gap(4.0)
                        .center_y()
                        .child(text("›").font(type_::LABEL).color(t.text_secondary))
                        .child(
                            text(format!("{n} earlier"))
                                .font(type_::LABEL)
                                .color(t.text_secondary),
                        ),
                ),
        );
    } else if s.history_expanded && s.history.len() > HISTORY_COLLAPSED_VISIBLE + 1 {
        thread = thread.child(
            el().w_full()
                .h(26.0)
                .px(14.0)
                .role("button")
                .label("Show less")
                .focusable(true)
                .on_press(|s: &mut State| {
                    s.history_expanded = false;
                })
                .child(text("Show less").font(type_::LABEL).color(t.text_secondary)),
        );
    }

    for (who, line) in &vm.one_liners {
        thread = thread.child(one_liner_row(*who, line, dark));
    }

    if let Some(notice) = s.notice.as_deref() {
        thread = thread.child(
            el().w_full()
                .px(14.0)
                .py(10.0)
                .border_sides([0.5, 0.0, 0.0, 0.0], t.separator)
                .fill(t.hover)
                .child(body_copy(notice, t.text).max_lines(10)),
        );
    } else if let Some(empty) = vm.empty_copy {
        thread = thread.child(
            el().w_full()
                .px(14.0)
                .py(10.0)
                .child(body_copy(empty, t.text_secondary).max_lines(8)),
        );
    }

    if let Some(card) = s.ix.open.as_ref() {
        thread = thread.child(open_card_panel(s, card, dark));
    } else if let Some(open) = vm.open_sherpa.as_deref() {
        // Fallback when history has a Sherpa turn but ix wasn't synced (e.g. cold load).
        let open_col = col()
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text("Sherpa")
                            .font(type_::LABEL)
                            .color(tok::accent(0, dark)),
                    )
                    .children(
                        vm.open_attention
                            .then(|| el().size(8.0, 8.0).radius(999.0).fill(tok::accent(0, dark))),
                    ),
            )
            .child(body_copy(open, t.text).max_lines(12));
        thread = thread.child(
            el().w_full()
                .px(14.0)
                .py(10.0)
                .border_sides([0.5, 0.0, 0.0, 0.0], t.separator)
                .fill(t.hover)
                .child(open_col),
        );
    }

    thread
}

fn kbd_chip(label: &str, dark: bool) -> El {
    let t = tok::theme(dark);
    el().px(5.0)
        .py(1.0)
        .radius(4.0)
        .border(1.0, t.card_border)
        .child(text(label).font(type_::LABEL).color(t.text_secondary))
}

fn action_chip_with_key(
    label: &str,
    key: Option<&str>,
    dark: bool,
    filled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let t = tok::theme(dark);
    let (fill, border, fg) = if filled {
        (
            tok::accent(0, dark),
            tok::accent(0, dark),
            if dark { Color::BLACK } else { Color::WHITE },
        )
    } else {
        (
            tok::accent(1, dark).alpha(0.18),
            tok::accent(1, dark),
            t.text,
        )
    };
    let mut row_el = row().gap(6.0).center_y().child(text(label).font(type_::LABEL).color(fg));
    if let Some(k) = key {
        row_el = row_el.child(kbd_chip(k, dark));
    }
    el().px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, border)
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(row_el)
}

fn open_card_panel(s: &State, card: &OpenCard, dark: bool) -> El {
    let t = tok::theme(dark);
    let mut open_col = col().w_full().gap(6.0);

    match card {
        OpenCard::Comment {
            body,
            tag,
            line_ref,
            has_attention,
        } => {
            let mut meta_row = row().w_full().gap(8.0).center_y().child(
                text("Sherpa")
                    .font(type_::LABEL)
                    .color(tok::accent(0, dark)),
            );
            if tag.offers_interrupt_menu() {
                let tag_label = format!("{} ▾", tag.label());
                meta_row = meta_row.child(
                    el().px(6.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(t.control_track)
                        .role("button")
                        .label(tag_label.clone())
                        .focusable(true)
                        .on_press(|s: &mut State| {
                            s.ix.interrupt_menu_open = !s.ix.interrupt_menu_open;
                        })
                        .child(text(tag_label).font(type_::LABEL).color(t.text_secondary)),
                );
            } else {
                meta_row = meta_row.child(
                    text(tag.label())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                );
            }
            if let Some((file, line)) = line_ref {
                meta_row = meta_row.child(
                    text(format!("{file}:{line}"))
                        .font(type_::LABEL)
                        .color(tok::accent(0, dark)),
                );
            } else if *has_attention {
                meta_row =
                    meta_row.child(el().size(8.0, 8.0).radius(999.0).fill(tok::accent(0, dark)));
            }
            open_col = open_col
                .child(meta_row)
                .child(body_copy(body, t.text).max_lines(12));

            if s.ix.interrupt_menu_open && tag.offers_interrupt_menu() {
                open_col = open_col.child(interrupt_menu(dark));
            }

            let mut acts = row().w_full().gap(8.0).flex_wrap().child(
                action_chip_with_key("Show line", Some("↵"), dark, false, action_show_line),
            );
            if s.ix.jump_back.as_ref().and_then(|j| j.was_line).is_some() {
                let back_n = s
                    .ix
                    .jump_back
                    .as_ref()
                    .and_then(|j| j.was_line)
                    .unwrap_or(0);
                let back_label = format!("Back to Ln {back_n}");
                acts = acts.child(
                    el().px(10.0)
                        .py(6.0)
                        .radius(8.0)
                        .fill(tok::accent(1, dark).alpha(0.18))
                        .border(1.0, tok::accent(1, dark))
                        .role("button")
                        .label(back_label.clone())
                        .focusable(true)
                        .on_press(action_back_from_jump)
                        .child(text(back_label).font(type_::LABEL).color(t.text)),
                );
            }
            acts = acts.child(action_chip_with_key(
                "Dismiss",
                Some("esc"),
                dark,
                false,
                action_dismiss_or_decline,
            ));
            open_col = open_col.child(acts);
            if let Some(notice) = s.ix.jump_notice.as_deref() {
                open_col = open_col.child(muted_line(notice, t.text_secondary));
            }
        }
        OpenCard::EditRequest {
            proposal,
            allow_note,
        } => {
            open_col = open_col
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text("Sherpa")
                                .font(type_::LABEL)
                                .color(tok::accent(0, dark)),
                        )
                        .child(
                            text("Edit request")
                                .font(type_::LABEL)
                                .color(t.text_secondary),
                        )
                        .child(
                            text(format!("{}:{}", proposal.file, proposal.line))
                                .font(type_::LABEL)
                                .color(tok::accent(0, dark)),
                        ),
                )
                .child(
                    body_copy(
                        format!("{} {}", proposal.rationale, proposal.scope),
                        t.text,
                    )
                    .max_lines(8),
                )
                .child(
                    col()
                        .w_full()
                        .gap(4.0)
                        .child(
                            text(format!("− {}", proposal.before))
                                .font(type_::LABEL)
                                .color(t.text_secondary)
                                .max_lines(2),
                        )
                        .child(
                            text(format!("+ {}", proposal.after))
                                .font(type_::LABEL)
                                .color(t.text)
                                .max_lines(2),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(action_chip_with_key(
                            "Allow",
                            Some("⌘↵"),
                            dark,
                            true,
                            action_allow_edit,
                        ))
                        .child(action_chip_with_key(
                            "Decline",
                            Some("esc"),
                            dark,
                            false,
                            action_dismiss_or_decline,
                        ))
                        .child(action_chip("Show line", dark, action_show_line)),
                );
            if let Some(note) = allow_note.as_deref() {
                open_col = open_col.child(muted_line(note, t.text_secondary));
            }
        }
        OpenCard::Applied { line, note, .. } => {
            // Only reached when the editor bridge reported applied: true.
            open_col = open_col
                .child(
                    text(format!("Applied to line {line}"))
                        .font(type_::LABEL)
                        .color(t.text),
                )
                .child(muted_line(note, t.text_secondary))
                .child(action_chip("Undo", dark, action_undo_applied));
        }
    }

    el().w_full()
        .px(14.0)
        .py(10.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], t.separator)
        .fill(t.hover)
        .child(open_col)
}

fn interrupt_menu(dark: bool) -> El {
    let t = tok::theme(dark);
    let current = prefs::interrupt_level();
    let levels = [
        InterruptLevel::OnlyWhenAsked,
        InterruptLevel::AlsoWhenStuck,
        InterruptLevel::AlsoWhenIErr,
    ];
    let mut menu = col()
        .w_full()
        .gap(2.0)
        .padding(8.0)
        .radius(8.0)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .child(
            text("Sherpa speaks up")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    for level in levels {
        let on = level == current;
        let label = level.label().to_string();
        menu = menu.child(
            el().w_full()
                .px(8.0)
                .py(6.0)
                .radius(6.0)
                .fill(if on {
                    tok::accent(0, dark).alpha(0.18)
                } else {
                    t.bg
                })
                .role("button")
                .label(label.clone())
                .focusable(true)
                .on_press(move |s: &mut State| {
                    interactions::set_interrupt_level(level);
                    s.ix.interrupt_menu_open = false;
                })
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(if on { "✓" } else { " " })
                                .font(type_::LABEL)
                                .color(tok::accent(0, dark))
                                .w(14.0),
                        )
                        .child(text(label).font(type_::LABEL).color(t.text)),
                ),
        );
    }
    menu
}

fn muted_line(content: impl Into<String>, color: Color) -> El {
    text(content.into()).font(type_::LABEL).color(color).max_lines(4)
}

fn composer(s: &State, dark: bool) -> El {
    let t = tok::theme(dark);
    let modality = prefs::current().input_modality;
    let mode = interactions::composer_mode(modality, &s.ix);

    match mode {
        ComposerMode::DemoListening { heard } => row()
            .w_full()
            .h(40.0)
            .mx(10.0)
            .mb(10.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(7.0)
            .border(1.0, tok::accent(3, dark))
            .fill(tok::accent(3, dark).alpha(0.12))
            .child(status_mark("listening", dark))
            .child(
                text(heard)
                    .font(type_::BODY)
                    .color(t.text)
                    .grow(1.0)
                    .max_lines(1),
            )
            .child(
                text("Demo — never sends")
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .max_lines(1),
            ),
        ComposerMode::Typing {
            show_hold_hint,
            hold_hint,
        } => {
            let mut row_el = row()
                .w_full()
                .h(40.0)
                .mx(10.0)
                .mb(10.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(7.0)
                .border(1.0, t.card_border)
                .child(
                    text_input(&s.ask_draft, type_::BODY)
                        .key("ask-draft")
                        .single_line()
                        .grow(1.0)
                        .placeholder(ASK_PLACEHOLDER, t.text_secondary)
                        .label("Ask Sherpa")
                        .on_edit(|s: &mut State| &mut s.ask_draft)
                        .on_submit(|s: &mut State, _tx| {
                            queue_ask(s);
                        }),
                );
            if show_hold_hint {
                row_el = row_el.child(
                    text(hold_hint)
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .max_lines(1),
                );
            }
            row_el.child(action_chip("Send", dark, queue_ask))
        }
    }
}

fn permission_actions(dark: bool, mismatch: bool) -> El {
    row()
        .w_full()
        .px(14.0)
        .gap(8.0)
        .flex_wrap()
        .child(action_chip("Open System Settings", dark, |_| {
            capture::open_screen_recording_settings();
        }))
        .child(action_chip("Recheck", dark, move |s| {
            let granted = if mismatch {
                capture::screen_recording_granted()
            } else {
                capture::request_screen_recording()
            };
            if granted {
                s.privacy = if s.last_frontmost.is_some() {
                    PrivacyStatus::Watching
                } else {
                    PrivacyStatus::Idle
                };
                s.clear_notice();
                return;
            }
            let settings_on = capture::running_as_packaged_sherpa()
                && capture::settings_appears_granted_for_sherpa() == Some(true);
            if mismatch || settings_on {
                s.privacy = PrivacyStatus::PermissionMismatch;
                s.set_notice(capture::PERMISSION_HINT_MISMATCH);
            } else {
                s.privacy = PrivacyStatus::NeedsPermission;
                s.set_notice(capture::PERMISSION_HINT_MISSING);
            }
            capture::open_screen_recording_settings();
        }))
}

/// Headless `--scene edit-request` still: write-with-permission card (not Applied).
pub fn scene_edit_request(s: &mut State) {
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.notice = None;
    s.history = vec![
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Can you fix that?".into(),
            attention: false,
        },
    ];
    s.offer_edit_request(editor_bridge::EditProposal {
        file: "day07.ml".into(),
        line: 8,
        rationale: "Change the branch to return compare s1 s2 so List.sort gets an int."
            .into(),
        scope: "edits line 8 only".into(),
        before: "if s1 <> s2 then b1".into(),
        after: "if s1 <> s2 then compare s1 s2".into(),
    });
}

/// Headless `--scene show-line` still: open comment + honest editor-not-connected notice.
pub fn scene_show_line(s: &mut State) {
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.notice = None;
    s.history = vec![HistoryEntry {
        context: "Zed".into(),
        body: "Line 8 returns b1, the bid. See day07.ml:8.".into(),
        attention: true,
    }];
    s.ix = InteractionState::from_history_tail(
        "Line 8 returns b1, the bid. See day07.ml:8.",
        true,
        SpeakTag::Mistake,
    );
    // Simulate Show line with the honest stub.
    let _ = interactions::show_line(&mut s.ix, editor_bridge::bridge());
    if let Some(n) = s.ix.jump_notice.clone() {
        s.set_notice(n);
    }
}

/// Headless `--scene voice-honest` still: Voice+typing with honest “not connected” composer.
pub fn scene_voice_honest(s: &mut State) {
    prefs::update(|p| p.input_modality = prefs::InputModality::VoiceAndTyping);
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.ix = InteractionState::default();
    s.set_notice("Voice input not connected yet. Typing still works.");
}

/// Headless `--scene voice-demo` still: labelled demo listening (SHERPA_VOICE_DEMO must be set by caller).
pub fn scene_voice_demo(s: &mut State) {
    prefs::update(|p| p.input_modality = prefs::InputModality::VoiceAndTyping);
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.ix.listening = true;
    s.ix.demo_preview = true;
    s.ix.heard = "Sort by a custom comparison".into();
    s.set_notice("Voice demo — preview only; release does not Ask Sherpa.");
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = prefs::appearance().is_dark(cx.system_dark());
    let t = tok::theme(dark);
    let insets = cx.chrome_insets();

    let mut body = col().w_full().grow(1.0).child(place_row(s, dark));

    if s.privacy.permission_blocked() {
        body = body.child(permission_actions(
            dark,
            s.privacy == PrivacyStatus::PermissionMismatch,
        ));
    }

    body = body.child(thread_panel(s, dark)).child(composer(s, dark));

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(titlebar(s, dark, insets.height))
        .child(body)
}

#[cfg(test)]
mod tests {
    //! Features: F1 portrait chrome; SHE-15 overflow copy stays wrappable; Ask Sherpa.
    use super::*;

    fn sample_state() -> State {
        State {
            paused: false,
            always_on_top: false,
            privacy: PrivacyStatus::Idle,
            notice: Some(FIRST_RUN_COPY.into()),
            history: Vec::new(),
            history_expanded: false,
            mode: CoachMode::Teaching,
            place_edit: TextEdit::new(""),
            place_prompted: false,
            place_user_set: false,
            ask_draft: blank_ask_draft(),
            api_key_present: false,
            api_key_source: None,
            last_frontmost: None,
            ix: InteractionState::default(),
            attention: None,
            window: Arc::new(Mutex::new(None)),
            flags: Arc::new(ControlFlags::default()),
            tray: StatusTray::new(),
            settings: SettingsBridge::new(),
        }
    }

    #[test]
    fn thread_view_collapses_earlier_turns_and_expands_latest_sherpa() {
        let history = vec![
            HistoryEntry {
                context: "Ask".into(),
                body: "You asked: Read stdin".into(),
                attention: false,
            },
            HistoryEntry {
                context: "Zed".into(),
                body: "In_channel.input_lines".into(),
                attention: false,
            },
            HistoryEntry {
                context: "Ask".into(),
                body: "You asked: Split spaces".into(),
                attention: false,
            },
            HistoryEntry {
                context: "Zed".into(),
                body: "String.split_on_char".into(),
                attention: false,
            },
            HistoryEntry {
                context: "Ask".into(),
                body: "You asked: Why b1?".into(),
                attention: false,
            },
            HistoryEntry {
                context: "Zed".into(),
                body: "Line 8 returns the bid.".into(),
                attention: true,
            },
        ];
        let collapsed = thread_view_model(&history, false, None, false);
        assert_eq!(collapsed.earlier_hidden, 2);
        assert_eq!(collapsed.one_liners.len(), 3);
        assert_eq!(
            collapsed.open_sherpa.as_deref(),
            Some("Line 8 returns the bid.")
        );
        assert!(collapsed.open_attention);
        assert_eq!(history_who(&history[0]), HistoryWho::You);
        assert_eq!(history_who(&history[1]), HistoryWho::Sherpa);

        let expanded = thread_view_model(&history, true, None, false);
        assert_eq!(expanded.earlier_hidden, 0);
        assert_eq!(expanded.one_liners.len(), 5);
    }

    #[test]
    fn titlebar_status_marks_cover_six_live_states() {
        // Listening is composer-only (interactions PR); titlebar uses these six.
        let keys: Vec<_> = [
            PrivacyStatus::Idle,
            PrivacyStatus::Watching,
            PrivacyStatus::Sending,
            PrivacyStatus::Paused,
            PrivacyStatus::NeedsPermission,
            PrivacyStatus::PermissionMismatch,
        ]
        .into_iter()
        .map(PrivacyStatus::mark_key)
        .collect();
        assert_eq!(
            keys,
            [
                "idle",
                "watching",
                "thinking",
                "paused",
                "permission",
                "mismatch"
            ]
        );
        assert_eq!(
            PrivacyStatus::PermissionMismatch.label(None),
            "Fix Screen Recording"
        );
        assert_eq!(
            PrivacyStatus::NeedsPermission.label(None),
            "Needs Screen Recording"
        );
    }

    #[test]
    fn she15_portrait_copy_is_long_enough_to_need_wrap() {
        assert!(FIRST_RUN_COPY.len() > 80);
        assert!(IDLE_COPY.len() > 40);
        assert!(capture::PERMISSION_HINT_MISSING.len() > 40);
        assert!(capture::PERMISSION_HINT_MISMATCH.len() > 40);
    }

    #[test]
    fn thinking_label_replaces_sending() {
        let label = PrivacyStatus::Sending.label(Some("Zed"));
        assert!(label.starts_with("Thinking"));
        assert!(!label.contains("Sending"));
    }

    #[test]
    fn conversation_history_keeps_context_and_attention() {
        let mut s = sample_state();
        s.push_history("Zed · auth.rs", "Surface the Result.", true);
        s.push_history("Zed · middleware.ts", "Tokens before the handler.", false);
        assert_eq!(s.history.len(), 2);
        assert_eq!(s.history[0].context, "Zed · auth.rs");
        assert!(s.history[0].attention);
        assert!(s.notice.is_none());
    }

    #[test]
    fn infer_place_from_file_title() {
        assert_eq!(
            infer_place_from_context("Zed", Some("auth.rs — sherpa")),
            PlaceGuess::Inferred("auth.rs".into())
        );
        assert_eq!(
            infer_place_from_context("Zed", Some("Zed")),
            PlaceGuess::Unsure
        );
        assert_eq!(infer_place_from_context("Zed", None), PlaceGuess::Unsure);
    }

    #[test]
    fn extract_working_on_statement() {
        assert_eq!(
            extract_place_statement("I'm working on auth middleware"),
            Some("auth middleware".into())
        );
        assert_eq!(extract_place_statement("What am I missing?"), None);
    }

    #[test]
    fn consider_place_does_not_pollute_prefs_struct() {
        let mut s = sample_state();
        s.consider_place_from_capture("Zed", Some("auth.rs — sherpa"));
        assert_eq!(s.your_place(), "auth.rs");
        // your place lives in SQLite, not the Prefs settings blob.
        let Ok(json) = serde_json::to_string(&prefs::current()) else {
            panic!("prefs json should serialize");
        };
        assert!(
            !json.contains("your_place"),
            "inferred place must not appear in Prefs: {json}"
        );
    }

    fn api_key_env_lock() -> &'static std::sync::Mutex<()> {
        static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
        LOCK.get_or_init(|| std::sync::Mutex::new(()))
    }

    fn with_test_api_key<R>(f: impl FnOnce() -> R) -> R {
        // queue_ask refreshes presence from env/Keychain — seed env for ready-path tests.
        let _guard = api_key_env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var("OPENAI_API_KEY").ok();
        // SAFETY: held under api_key_env_lock; restored before unlock.
        unsafe { std::env::set_var("OPENAI_API_KEY", "sk-test-not-real") };
        let out = f();
        match previous {
            Some(v) => unsafe { std::env::set_var("OPENAI_API_KEY", v) },
            None => unsafe { std::env::remove_var("OPENAI_API_KEY") },
        }
        out
    }

    fn without_test_api_key<R>(f: impl FnOnce() -> R) -> R {
        let _guard = api_key_env_lock().lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var("OPENAI_API_KEY").ok();
        unsafe { std::env::remove_var("OPENAI_API_KEY") };
        let out = f();
        if let Some(v) = previous {
            unsafe { std::env::set_var("OPENAI_API_KEY", v) };
        }
        out
    }

    #[test]
    fn queue_ask_refuses_when_paused() {
        with_test_api_key(|| {
            let mut s = sample_state();
            s.paused = true;
            s.ask_draft = TextEdit::new("What broke?");
            queue_ask(&mut s);
            assert_eq!(s.notice.as_deref(), Some(ASK_PAUSED));
            assert!(
                !s.flags
                    .force_speak
                    .load(std::sync::atomic::Ordering::Relaxed)
            );
            assert!(s.flags.peek_pending_ask().is_none());
        });
    }

    #[test]
    fn queue_ask_opens_settings_without_key() {
        without_test_api_key(|| {
            let mut s = sample_state();
            s.api_key_present = true; // refresh must clear this
            s.ask_draft = TextEdit::new("What broke?");
            queue_ask(&mut s);
            assert_eq!(s.notice.as_deref(), Some(ASK_MISSING_KEY));
            assert!(!s.api_key_present);
            assert!(
                !s.flags
                    .force_speak
                    .load(std::sync::atomic::Ordering::Relaxed)
            );
            assert!(s.flags.peek_pending_ask().is_none());
        });
    }

    #[test]
    fn queue_ask_place_statement_updates_memory_without_force_speak() {
        with_test_api_key(|| {
            let mut s = sample_state();
            s.ask_draft = TextEdit::new("I'm working on auth middleware");
            queue_ask(&mut s);
            assert_eq!(s.your_place(), "auth middleware");
            assert!(s.place_user_set);
            assert_eq!(s.notice.as_deref(), Some(PLACE_GOT_IT));
            assert!(
                !s.flags
                    .force_speak
                    .load(std::sync::atomic::Ordering::Relaxed)
            );
            assert!(s.flags.peek_pending_ask().is_none());
            assert_eq!(s.history.len(), 1);
        });
    }

    #[test]
    fn queue_ask_typed_question_reaches_pending_ask_and_force_speak() {
        with_test_api_key(|| {
            let mut s = sample_state();
            s.last_frontmost = Some("Zed".into());
            s.ask_draft = TextEdit::new("Why is this Result swallowed?");
            queue_ask(&mut s);
            assert!(
                s.flags
                    .force_speak
                    .load(std::sync::atomic::Ordering::Relaxed)
            );
            assert_eq!(
                s.flags.peek_pending_ask().as_deref(),
                Some("Why is this Result swallowed?")
            );
            assert_eq!(s.notice.as_deref(), Some(ASK_QUEUED));
            assert!(s.ask_draft.text.trim().is_empty());
            assert_eq!(s.history.len(), 1);
            assert!(s.history[0].body.contains("Why is this Result swallowed?"));
            // take_pending_ask hands the question to the coach turn (model request).
            assert_eq!(
                s.flags.take_pending_ask().as_deref(),
                Some("Why is this Result swallowed?")
            );
            assert!(s.flags.peek_pending_ask().is_none());
        });
    }

    #[test]
    fn queue_ask_empty_send_still_force_speaks_without_question() {
        with_test_api_key(|| {
            let mut s = sample_state();
            s.ask_draft = blank_ask_draft();
            queue_ask(&mut s);
            assert!(
                s.flags
                    .force_speak
                    .load(std::sync::atomic::Ordering::Relaxed)
            );
            assert!(s.flags.peek_pending_ask().is_none());
            assert_eq!(s.notice.as_deref(), Some(ASK_QUEUED));
        });
    }

    #[test]
    fn coach_mode_persists_via_prefs_for_settings_coach() {
        // Design r3: Teaching / Reference only in Settings → Coach (no portrait chips).
        let mut s = sample_state();
        s.mode = CoachMode::Teaching;
        prefs::update(|p| p.coach_mode = CoachMode::Teaching);
        s.mode = CoachMode::Reference;
        prefs::update(|p| p.coach_mode = CoachMode::Reference);
        assert_eq!(prefs::current().coach_mode, CoachMode::Reference);
        assert_eq!(s.mode, CoachMode::Reference);
        assert!(!CoachMode::Teaching.help().is_empty());
        assert!(!CoachMode::Reference.help().is_empty());
    }
}
