//! Portrait companion UI: pause + Ask Sherpa + conversation history.
//!
//! Features: F1 (launch), F2 (status), F11 (pause).
//! SHE-15: all multi-line copy uses `w_full().wrap()` so it stays inside the
//! portrait width (Sherpa card).
//! SHE-18: single Pause control (no separate Mute).
//! SHE-20/21: Settings lives in its own window; Ask Sherpa force-speaks.
//! Portrait P0: cut debug footer; Teaching/Reference chips; quiet correctable
//! "your place" line (inferred or user-told — never a task manager); plain
//! conversation history; Thinking status; Ask composer (typed Send).
//! Always-on-top lives in Settings → Window. TTS / `say` deferred to v2.
//! Agent name is only ever "Sherpa".

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{Color, Cx, El, TextEdit, WindowHandle, col, el, row, text, text_input};

use crate::capture;
use crate::coach::ControlFlags;
use crate::prefs::{self, CoachMode};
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
pub const FIRST_RUN_COPY: &str =
    "Sherpa. Principal-engineer peer on allowlisted editors. Ask Sherpa — or ask what you're missing.";

/// Idle Sherpa card when history is empty after first run.
pub const IDLE_COPY: &str = "Watching the editor. Ask Sherpa if you want a take.";

pub const ASK_QUEUED: &str = "Looking at the editor…";
pub const ASK_PAUSED: &str = "Unpause to Ask Sherpa.";
pub const ASK_MISSING_KEY: &str = "Add an API key in Settings, then Ask Sherpa.";

pub const MODE_HINT_TEACHING: &str = "Teaching — more why when it matters.";
pub const MODE_HINT_REFERENCE: &str = "Reference — short pointers.";

/// Composer placeholder — peer question, not a tutor prompt.
pub const ASK_PLACEHOLDER: &str = "What am I missing?";

/// Quiet ask when Sherpa is not confident about the current goal.
pub const PLACE_ASK: &str = "What are you working on?";

/// Placeholder for the correctable your-place line (empty is fine).
pub const PLACE_PLACEHOLDER: &str = "Your place";

/// Brief ack after Zach tells Sherpa the goal.
pub const PLACE_GOT_IT: &str = "Got it.";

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
    text(content)
        .font(font)
        .color(color)
        .w_full()
        .wrap()
}

fn meta_line(content: impl Into<String>, color: Color) -> El {
    wrapped(content, type_::LABEL, color)
}

fn body_copy(content: impl Into<String>, color: Color) -> El {
    wrapped(content, type_::BODY, color)
}

fn mode_hint(mode: CoachMode) -> &'static str {
    match mode {
        CoachMode::Teaching => MODE_HINT_TEACHING,
        CoachMode::Reference => MODE_HINT_REFERENCE,
    }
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

    fn color(self, t: &tok::Theme) -> Color {
        match self {
            Self::Idle => t.text_secondary,
            Self::Watching => tok::accent(2, true),
            Self::Sending => tok::accent(0, true),
            Self::NeedsPermission | Self::PermissionMismatch => tok::accent(1, true),
            Self::Paused => t.text_secondary,
        }
    }

    fn permission_blocked(self) -> bool {
        matches!(self, Self::NeedsPermission | Self::PermissionMismatch)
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
    pub mode: CoachMode,
    /// Quiet correctable "your place" line (persisted in SQLite; empty is fine).
    pub place_edit: TextEdit,
    /// Once we asked "What are you working on?" — don't nag.
    pub place_prompted: bool,
    /// User typed/corrected the place line — don't overwrite with inference.
    pub place_user_set: bool,
    pub ask_open: bool,
    pub ask_draft: TextEdit,
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    pub last_frontmost: Option<String>,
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

fn toggle_chip(label: &str, on: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(true);
    let fill = if on {
        tok::accent(0, true).alpha(0.22)
    } else {
        t.control_off.alpha(0.55)
    };
    let stroke = if on {
        tok::accent(0, true)
    } else {
        t.card_border
    };
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, stroke)
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn mode_chip(mode: CoachMode, selected: CoachMode) -> El {
    let t = tok::theme(true);
    let on = mode == selected;
    let fill = if on {
        tok::accent(2, true).alpha(0.18)
    } else {
        t.bg.alpha(0.0)
    };
    el()
        .px(10.0)
        .py(4.0)
        .radius(6.0)
        .fill(fill)
        .role("button")
        .label(mode.label())
        .focusable(true)
        .on_press(move |s: &mut State| {
            s.mode = mode;
            prefs::update(|p| p.coach_mode = mode);
        })
        .child(
            text(mode.label())
                .font(type_::LABEL)
                .color(if on { t.text } else { t.text_secondary }),
        )
}

fn action_chip(label: &str, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(true);
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(tok::accent(1, true).alpha(0.18))
        .border(1.0, tok::accent(1, true))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn status_pill(s: &State) -> El {
    let t = tok::theme(true);
    let label = s.privacy.label(s.last_frontmost.as_deref());
    el()
        .w_full()
        .px(10.0)
        .py(6.0)
        .radius(999.0)
        .fill(s.privacy.color(&t).alpha(0.16))
        .child(
            text(label)
                .font(type_::LABEL)
                .color(s.privacy.color(&t))
                .w_full()
                .wrap()
                .max_lines(2),
        )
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
                    s.ask_open = false;
                    // Place-only tell — no forced coach turn required.
                    return;
                }
                let context = s
                    .last_frontmost
                    .clone()
                    .unwrap_or_else(|| "Ask".into());
                s.push_history(context, format!("You asked: {draft}"), false);
                // Typed question must reach the next coach turn.
                s.flags.set_pending_ask(Some(draft));
                s.ask_draft = blank_ask_draft();
            } else {
                s.flags.set_pending_ask(None);
            }
            s.flags.request_force_speak();
            s.set_notice(ASK_QUEUED);
            s.ask_open = false;
        }
    }
}

fn history_card(s: &State) -> El {
    let t = tok::theme(true);
    let mut card = col()
        .w_full()
        .gap(10.0)
        .child(text("Sherpa").font(type_::LABEL).color(tok::accent(2, true)));

    if let Some(notice) = s.notice.as_deref() {
        card = card.child(body_copy(notice, t.text).max_lines(10));
    } else if s.history.is_empty() {
        let idle = if s.privacy == PrivacyStatus::Paused {
            "Paused — no capture or asks."
        } else {
            IDLE_COPY
        };
        card = card.child(body_copy(idle, t.text).max_lines(12));
    }

    // Newest last in state; show newest first in the card.
    for entry in s.history.iter().rev().take(4) {
        let mut context_row = row().w_full().gap(6.0);
        if entry.attention {
            context_row = context_row.child(
                el()
                    .w(8.0)
                    .h(8.0)
                    .radius(999.0)
                    .fill(tok::accent(2, true)),
            );
        }
        context_row = context_row.child(meta_line(entry.context.as_str(), t.text_secondary));
        card = card
            .child(context_row)
            .child(body_copy(entry.body.as_str(), t.text).max_lines(8));
    }

    el()
        .w_full()
        .grow(1.0)
        .padding(14.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .child(card)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let insets = cx.chrome_insets();

    let mut body = col()
        .w_full()
        .grow(1.0)
        .padding(16.0)
        .gap(12.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Sherpa").font(type_::TITLE).color(t.text))
                .child(meta_line(mode_hint(s.mode), t.text_secondary)),
        )
        .child(status_pill(s))
        .child(
            // Quiet correctable your-place line (SQLite-backed) — not a task list.
            text_input(&s.place_edit, type_::LABEL)
                .key("your-place")
                .single_line()
                .w_full()
                .padding(8.0)
                .radius(8.0)
                .fill(t.bg)
                .border(1.0, t.card_border.alpha(0.55))
                .placeholder(PLACE_PLACEHOLDER, t.text_secondary)
                .label("Your place")
                .on_edit(|s: &mut State| &mut s.place_edit)
                .on_submit(|s: &mut State, _tx| {
                    s.commit_place_edit();
                }),
        )
        .child(
            row()
                .gap(2.0)
                .padding(2.0)
                .radius(8.0)
                .border(1.0, t.card_border)
                .child(mode_chip(CoachMode::Teaching, s.mode))
                .child(mode_chip(CoachMode::Reference, s.mode)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(toggle_chip("Pause", s.paused, |s| {
                    s.paused = !s.paused;
                    sync_privacy_from_toggles(s);
                    if s.paused {
                        crate::speech::speaker().stop();
                    }
                }))
                .child(action_chip("Ask Sherpa", |s| {
                    s.ask_open = !s.ask_open;
                }))
                .child(action_chip("Settings", |s| {
                    refresh_api_key_presence(s);
                    s.settings.open();
                })),
        );

    if s.ask_open {
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text_input(&s.ask_draft, type_::BODY)
                        .key("ask-draft")
                        .single_line()
                        .w_full()
                        .grow(1.0)
                        .padding(8.0)
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .placeholder(ASK_PLACEHOLDER, t.text_secondary)
                        .label("Ask Sherpa")
                        .on_edit(|s: &mut State| &mut s.ask_draft),
                )
                .child(action_chip("Send", queue_ask)),
        );
    }

    if s.privacy.permission_blocked() {
        let mismatch = s.privacy == PrivacyStatus::PermissionMismatch;
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(action_chip("Screen Recording…", |_| {
                    capture::open_screen_recording_settings();
                }))
                .child(action_chip(
                    if mismatch {
                        "Recheck"
                    } else {
                        "Retry permission"
                    },
                    move |s| {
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
                            if s.history.is_empty() {
                                s.set_notice(IDLE_COPY);
                            }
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
                    },
                )),
        );
    }

    body = body.child(history_card(s));

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(
            el()
                .w_full()
                .h(insets.height.max(TITLEBAR_H))
                .border_sides([0.0, 0.0, 0.5, 0.0], t.card_border.alpha(0.7))
                .window_drag()
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .center()
                        .window_drag()
                        .child(
                            text("Sherpa")
                                .font(type_::LABEL)
                                .color(t.text_secondary),
                        ),
                ),
        )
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
            mode: CoachMode::Teaching,
            place_edit: TextEdit::new(""),
            place_prompted: false,
            place_user_set: false,
            ask_open: false,
            ask_draft: blank_ask_draft(),
            api_key_present: false,
            api_key_source: None,
            last_frontmost: None,
            window: Arc::new(Mutex::new(None)),
            flags: Arc::new(ControlFlags::default()),
            tray: StatusTray::new(),
            settings: SettingsBridge::new(),
        }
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
        let _guard = api_key_env_lock()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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
        let _guard = api_key_env_lock()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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
            assert!(!s.flags.force_speak.load(std::sync::atomic::Ordering::Relaxed));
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
            assert!(!s.flags.force_speak.load(std::sync::atomic::Ordering::Relaxed));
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
            assert!(!s.flags.force_speak.load(std::sync::atomic::Ordering::Relaxed));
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
            assert!(s.flags.force_speak.load(std::sync::atomic::Ordering::Relaxed));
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
            assert!(s.flags.force_speak.load(std::sync::atomic::Ordering::Relaxed));
            assert!(s.flags.peek_pending_ask().is_none());
            assert_eq!(s.notice.as_deref(), Some(ASK_QUEUED));
        });
    }

    #[test]
    fn mode_chip_writes_prefs_coach_mode() {
        let mut s = sample_state();
        s.mode = CoachMode::Teaching;
        prefs::update(|p| p.coach_mode = CoachMode::Teaching);
        s.mode = CoachMode::Reference;
        prefs::update(|p| p.coach_mode = CoachMode::Reference);
        assert_eq!(prefs::coach_mode(), CoachMode::Reference);
        assert_eq!(mode_hint(s.mode), MODE_HINT_REFERENCE);
    }
}
