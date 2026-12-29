//! Portrait companion UI: pause + Ask Sherpa + conversation history.
//!
//! Features: F1 (launch), F2 (status), F11 (pause).
//! SHE-15: all multi-line copy uses `w_full().wrap()` so it stays inside the
//! portrait width (Sherpa card).
//! SHE-18: single Pause control (no separate Mute).
//! SHE-20/21: Settings lives in its own window; Ask Sherpa force-speaks.
//! Design r3 shell: status + Pause + Settings in the titlebar; a correctable
//! place line; history as one-liners with “N earlier” collapse and latest Sherpa
//! comment expanded; always-visible Ask composer. No mode chips, timestamps,
//! or route-line spine. Reply modes live in Settings → Replies only.
//! Always-on-top + Appearance live in Settings → General. TTS / `say` deferred.
//! Agent name is only ever "Sherpa".

use std::sync::{Arc, Mutex, OnceLock};

use rune::{
    AppHandle, ChromeInsets, Color, Cx, El, Icon, TextEdit, Tx, WindowHandle, col, el, icon, row,
    text, text_input,
};

use crate::theme::{self, ty};

use crate::coach::ControlFlags;
use crate::editor_bridge;
use crate::interactions::{self, ComposerMode, InteractionState, OpenCard, SpeakTag};
use crate::overlay::AttentionOverlay;
use crate::prefs::{self, InterruptLevel};
use crate::secrets::{self, ApiKeySource};
use crate::settings::SettingsBridge;
use crate::store::{self, YourPlace};
use crate::tray::StatusTray;

static PORTRAIT_APP: Mutex<Option<AppHandle<State>>> = Mutex::new(None);

/// Bind the live portrait handle so editor AX work can run off the UI thread.
pub fn bind_portrait_app(handle: AppHandle<State>) {
    if let Ok(mut slot) = PORTRAIT_APP.lock() {
        *slot = Some(handle);
    }
}

pub(crate) fn portrait_app_handle() -> Option<AppHandle<State>> {
    portrait_app()
}

fn portrait_app() -> Option<AppHandle<State>> {
    PORTRAIT_APP.lock().ok().and_then(|g| g.clone())
}

pub const PORTRAIT_SIZE: (f32, f32) = (372.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (320.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (420.0, 900.0);

/// Height of the Rune custom titlebar band (traffic lights + drag).
/// Matches a normal macOS caption strip; Rune centers the lights in this band.
pub const TITLEBAR_H: f32 = 38.0;

/// Gap after `ChromeInsets.leading` (the trailing edge of the traffic lights).
/// Rune's custom titlebar example uses the same 12pt so the title never sits
/// flush against the green button.
pub const TITLE_AFTER_LIGHTS: f32 = 12.0;

/// Headless / no-chrome fallback when `ChromeInsets.leading` is 0.
pub const TITLE_LEADING_FALLBACK: f32 = 75.0;

/// Left inset for the custom titlebar title. Live macOS uses the traffic-light
/// inset plus breathing room; fidelity snaps paint their own 12pt lights at 13pt.
pub fn titlebar_leading(paint_lights: bool, insets: ChromeInsets) -> f32 {
    if paint_lights {
        TITLE_LEADING_FIDELITY
    } else {
        title_after_lights(insets.leading)
    }
}

/// Fidelity chrome paints 12pt lights inside this left inset (mock title X).
const TITLE_LEADING_FIDELITY: f32 = 13.0;

fn title_after_lights(leading: f32) -> f32 {
    if leading < 1.0 {
        TITLE_LEADING_FALLBACK
    } else {
        leading + TITLE_AFTER_LIGHTS
    }
}

/// Last live titlebar chrome recorded from `view` / `titlebar`.
#[derive(Clone, Copy, Debug)]
pub struct LiveTitlebar {
    pub inset: f32,
    pub title_x: f32,
}

static LIVE_TITLEBAR: OnceLock<Mutex<Option<LiveTitlebar>>> = OnceLock::new();
static LIVE_HISTORY: OnceLock<Mutex<LiveHistory>> = OnceLock::new();

#[derive(Clone, Debug, Default)]
struct LiveHistory {
    expanded: bool,
    toggle: Option<String>,
}

fn live_titlebar_slot() -> &'static Mutex<Option<LiveTitlebar>> {
    LIVE_TITLEBAR.get_or_init(|| Mutex::new(None))
}

fn live_history_slot() -> &'static Mutex<LiveHistory> {
    LIVE_HISTORY.get_or_init(|| Mutex::new(LiveHistory::default()))
}

fn title_left_x(paint_lights: bool, insets: ChromeInsets) -> f32 {
    let leading = titlebar_leading(paint_lights, insets);
    if paint_lights {
        // Fidelity chrome paints 12pt lights after the 13pt inset, then 14pt pad.
        leading + 52.0 + 14.0
    } else {
        leading
    }
}

fn record_live_titlebar(paint_lights: bool, insets: ChromeInsets) {
    let snap = LiveTitlebar {
        inset: insets.leading,
        title_x: title_left_x(paint_lights, insets),
    };
    *live_titlebar_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(snap);
}

/// Runtime `ChromeInsets.leading` and title left x from the last portrait frame.
pub fn live_titlebar() -> Option<LiveTitlebar> {
    *live_titlebar_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Laid-out portrait rects `[x, y, w, h]` from the last live frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct LivePortraitLayout {
    pub titlebar: Option<[f32; 4]>,
    pub banner: Option<[f32; 4]>,
    pub place: Option<[f32; 4]>,
    pub banner_visible: bool,
    pub inset_leading: f32,
    pub inset_height: f32,
}

static LIVE_LAYOUT: OnceLock<Mutex<LivePortraitLayout>> = OnceLock::new();

fn live_layout_slot() -> &'static Mutex<LivePortraitLayout> {
    LIVE_LAYOUT.get_or_init(|| Mutex::new(LivePortraitLayout::default()))
}

fn record_layout_chrome(insets: ChromeInsets, banner_visible: bool) {
    let mut slot = live_layout_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    slot.inset_leading = insets.leading;
    slot.inset_height = insets.height;
    slot.banner_visible = banner_visible;
    if !banner_visible {
        slot.banner = None;
    }
}

fn record_titlebar_layout(rect: [f32; 4]) {
    live_layout_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .titlebar = Some(rect);
}

fn record_banner_layout(rect: [f32; 4]) {
    let mut slot = live_layout_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    slot.banner = Some(rect);
    slot.banner_visible = true;
}

fn record_place_layout(rect: [f32; 4]) {
    live_layout_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .place = Some(rect);
}

/// Last measured portrait layout (titlebar, hook banner, place row).
pub fn live_layout() -> LivePortraitLayout {
    *live_layout_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Pure stack used by tests: healthy hooks take no banner space.
#[cfg(test)]
pub fn portrait_stack(titlebar_h: f32, banner_h: f32) -> (f32, f32, f32) {
    let banner_y = titlebar_h;
    let place_y = titlebar_h + banner_h.max(0.0);
    (banner_y, place_y, banner_h.max(0.0))
}

fn record_live_history(s: &State) {
    *live_history_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = LiveHistory {
        expanded: s.history_expanded,
        toggle: history_toggle_label(s),
    };
}

/// History expand state from the last portrait frame.
pub fn live_history() -> (bool, Option<String>) {
    let snap = live_history_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    (snap.expanded, snap.toggle)
}

/// Label of the history disclosure, if the thread currently shows one.
pub fn history_toggle_label(s: &State) -> Option<String> {
    let vm = thread_view_model(
        &s.history,
        s.history_expanded,
        s.notice.as_deref(),
        s.paused,
        s.ix.open.is_some(),
    );
    if vm.earlier_hidden > 0 {
        Some(format!("{} earlier", vm.earlier_hidden))
    } else if s.history_expanded && s.history.len() > HISTORY_COLLAPSED_VISIBLE + 1 {
        Some("Show less".into())
    } else {
        None
    }
}

/// Same press path as the history disclosure button. Returns false if hidden.
pub fn toggle_history_expanded(s: &mut State) -> bool {
    if history_toggle_label(s).is_none() {
        return false;
    }
    s.history_expanded = !s.history_expanded;
    true
}

/// First-run / empty Sherpa card copy — peer tone, no Decisions jargon.
pub const FIRST_RUN_COPY: &str = "Ask Sherpa if you want a take.";

/// Idle Sherpa card when history is empty after first run.
pub const IDLE_COPY: &str = "Watching the editor. Ask Sherpa if you want a take.";

pub const ASK_QUEUED: &str = "Looking at the editor…";
pub const ASK_PAUSED: &str = "Resume to Ask Sherpa.";
pub const ASK_MISSING_KEY: &str = "Add an API key in Settings → Apps & Access.";

/// Composer placeholder (r3).
pub const ASK_PLACEHOLDER: &str = "Ask Sherpa";

/// Placeholder for the correctable place line. Never a visible label.
pub const PLACE_PLACEHOLDER: &str = "Your place";

pub const CAPTURE_FAILED: &str = "Couldn't capture the editor window.";
pub const NETWORK_FAILED: &str = "Couldn't reach OpenAI. Ask Sherpa again.";
pub const REQUEST_FAILED: &str = "Couldn't finish that request.";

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
    wrapped(content, ty::BODY, color)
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

/// Titlebar status. Screen Recording blocking lives on the top banner, so the
/// titlebar keeps Watching / Idle / Thinking / Paused / Listening.
fn titlebar_status(s: &State) -> (&'static str, String) {
    if s.ix.listening {
        return ("listening", "Listening".to_string());
    }
    if s.paused || s.privacy == PrivacyStatus::Paused {
        return ("paused", PrivacyStatus::Paused.label(None));
    }
    if s.privacy == PrivacyStatus::Sending {
        return (
            s.privacy.mark_key(),
            PrivacyStatus::Sending.label(s.last_frontmost.as_deref()),
        );
    }
    if s.last_frontmost.is_some() {
        (
            PrivacyStatus::Watching.mark_key(),
            PrivacyStatus::Watching.label(s.last_frontmost.as_deref()),
        )
    } else {
        (
            PrivacyStatus::Idle.mark_key(),
            PrivacyStatus::Idle.label(None),
        )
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
    open_card: bool,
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
        Some(entry) if open_card && history_who(entry) == HistoryWho::Sherpa => (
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
    /// Expanded one-liner index in the current thread projection.
    pub history_row_expanded: Option<usize>,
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
    /// Last allowlisted editor pid (Show line targets this — not frontmost).
    pub last_editor_pid: Option<i32>,
    /// Show line / edit request / hold-to-talk / interrupt menu.
    pub ix: InteractionState,
    /// Ring re-show for Show line (set after overlay attach).
    pub attention: Option<AttentionOverlay>,
    pub window: Arc<Mutex<Option<WindowHandle>>>,
    pub flags: Arc<ControlFlags>,
    pub tray: Arc<StatusTray>,
    pub settings: SettingsBridge,
    /// Live pipeline snapshot from the decide loop.
    pub debug: crate::debug::DebugSnapshot,
    /// Debug strip expanded (collapsible).
    pub debug_expanded: bool,
    /// Fidelity `--scene debug` paints the strip without flipping prefs.
    pub debug_preview: bool,
    /// Fidelity `--scene os-hook` / `screen-recording` paints the blocking banner.
    pub hook_banner_preview: Option<crate::hook_health::HookBanner>,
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

    pub fn push_history_tagged(
        &mut self,
        context: impl Into<String>,
        body: impl Into<String>,
        attention: bool,
        tag: SpeakTag,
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
        if !entry.body.starts_with("You asked:") && !entry.body.starts_with("You said:") {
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
            }
            PlaceGuess::Unsure => {}
        }
    }

    /// Persist the place line after every edit (not only Return).
    /// Does **not** rewrite `place_edit` — replacing the buffer resets the caret
    /// and collapses trailing spaces while the user is still typing.
    pub fn commit_place_edit(&mut self) {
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
    action_chip_enabled(label, dark, true, on_press)
}

fn action_chip_enabled(
    label: &str,
    dark: bool,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let t = theme::get(dark);
    let fg = if enabled { t.t2 } else { t.t3 };
    let mut chip = el()
        .h(24.0)
        .px(6.0)
        .radius(5.0)
        .role("button")
        .label(label)
        .focusable(enabled)
        .child(text(label).font(ty::META).color(fg));
    if enabled {
        chip = chip.on_press(on_press);
    }
    chip
}

fn sync_privacy_from_toggles(s: &mut State) {
    s.flags
        .paused
        .store(s.paused, std::sync::atomic::Ordering::Relaxed);
    if s.paused {
        crate::activity::set_input_paused(true);
        crate::activity::discard_queued_live();
    }
    // Unpause leaves the HID gate closed until the decide loop discards the pause window.
    crate::activity::notify_control();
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

fn jump_ctx(s: &State) -> editor_bridge::JumpContext {
    editor_bridge::JumpContext::new(s.paused, s.last_editor_pid)
}

fn decorate_show_line_notice(notice: String, ring_reshown: bool) -> String {
    if !ring_reshown {
        return notice;
    }
    if notice.to_ascii_lowercase().contains("moved to line") {
        format!(
            "Ring shown and cursor moved{}",
            notice.trim_start_matches("Cursor moved")
        )
    } else if editor_bridge::notice_needs_accessibility(&notice)
        || notice == editor_bridge::EDITOR_NOT_CONNECTED
    {
        format!("Ring shown. {notice}")
    } else {
        notice
    }
}

fn show_line_succeeded(result: &Result<editor_bridge::JumpResult, String>) -> bool {
    result.is_ok()
}

fn apply_show_line_commit(
    s: &mut State,
    line: u32,
    result: Result<editor_bridge::JumpResult, String>,
    ring_reshown: bool,
) {
    let ok = show_line_succeeded(&result);
    let notice = interactions::commit_show_line(&mut s.ix, line, result);
    if ok {
        // Success is the Back control. Drop redundant show-line copy.
        s.ix.jump_notice = None;
        s.clear_notice();
        let _ = (ring_reshown, notice);
        return;
    }
    let notice = decorate_show_line_notice(notice, ring_reshown);
    s.ix.jump_notice = Some(notice.clone());
    s.set_notice(notice);
}

/// Run editor bridge work on a worker thread; post only resulting state via `update`.
/// Activate-wait / AX must never run inside `AppHandle::update` (that is the UI thread).
pub(crate) fn action_show_line(s: &mut State) {
    let Some((file, line)) = interactions::show_line_target(s.ix.open.as_ref()) else {
        // Hidden/disabled path — never a silent success.
        return;
    };
    // Ring re-show is UI-only; AX reads still respect pause inside the bridge.
    let ring_reshown = if !s.paused
        && let Some(ring) = s.ix.last_ring
        && let Some(overlay) = s.attention.as_ref()
    {
        overlay.highlight(ring);
        true
    } else {
        false
    };
    let ctx = jump_ctx(s);
    if let Some(handle) = portrait_app() {
        std::thread::spawn(move || {
            let result = editor_bridge::bridge().jump_to_line(&file, line, ctx);
            handle.update(move |s, _| {
                apply_show_line_commit(s, line, result, ring_reshown);
            });
        });
    } else {
        // Headless scenes: no AppHandle — bridge on this thread is fine.
        if let Some((file, line)) = interactions::show_line_target(s.ix.open.as_ref()) {
            let result = editor_bridge::bridge().jump_to_line(&file, line, ctx);
            apply_show_line_commit(s, line, result, ring_reshown);
        }
    }
}

pub(crate) fn action_back_from_jump(s: &mut State) {
    let ctx = jump_ctx(s);
    if let Some(handle) = portrait_app() {
        let Some((file, range, ctx, was)) = interactions::back_jump_snapshot(&s.ix, ctx) else {
            return;
        };
        std::thread::spawn(move || {
            let result = editor_bridge::bridge().restore_selection(&file, range, ctx);
            handle.update(move |s, _| {
                let notice = interactions::commit_back_from_jump(&mut s.ix, was, result);
                s.set_notice(notice);
            });
        });
    } else if let Some(notice) =
        interactions::back_from_jump(&mut s.ix, editor_bridge::bridge(), ctx)
    {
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

/// If the Allow/Undo worker panics before `commit_*`, re-enable the buttons.
struct EditFlightResetGuard {
    handle: AppHandle<State>,
    armed: bool,
}

impl Drop for EditFlightResetGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let handle = self.handle.clone();
        handle.update(|s, _| {
            interactions::clear_edit_flight(&mut s.ix);
        });
    }
}

pub(crate) fn action_allow_edit(s: &mut State) {
    let ctx = jump_ctx(s);
    if let Some(handle) = portrait_app() {
        let Some(proposal) = interactions::begin_allow(&mut s.ix) else {
            return;
        };
        std::thread::spawn(move || {
            let mut guard = EditFlightResetGuard {
                handle: handle.clone(),
                armed: true,
            };
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                editor_bridge::bridge().apply_edit(&proposal, ctx)
            })) {
                Ok(r) => r,
                Err(_) => Err(editor_bridge::APPLY_PANIC.into()),
            };
            handle.update(move |s, _| {
                if let Some(note) = interactions::commit_allow_edit(&mut s.ix, proposal, result) {
                    s.set_notice(note);
                } else {
                    // Applied card is enough — clear any leftover strip.
                    s.clear_notice();
                }
            });
            guard.armed = false;
        });
    } else if let Some(note) = interactions::allow_edit(&mut s.ix, editor_bridge::bridge(), ctx) {
        s.set_notice(note);
    } else {
        // Applied success clears the strip; unavailable Allow is a no-op.
        if matches!(s.ix.open, Some(OpenCard::Applied { .. })) {
            s.clear_notice();
        }
    }
}

pub(crate) fn cancel_listening_from_key(s: &mut State) {
    if s.ix.stt_active || crate::stt::is_listening() {
        let _ = crate::stt::stop_listening();
    }
    interactions::cancel_listening(&mut s.ix);
    s.clear_notice();
}

pub(crate) fn action_undo_applied(s: &mut State) {
    let ctx = jump_ctx(s);
    if let Some(handle) = portrait_app() {
        if !interactions::begin_undo(&mut s.ix) {
            return;
        }
        std::thread::spawn(move || {
            let mut guard = EditFlightResetGuard {
                handle: handle.clone(),
                armed: true,
            };
            let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                editor_bridge::bridge().undo_last_apply(ctx)
            })) {
                Ok(r) => r,
                Err(_) => Err(editor_bridge::UNDO_PANIC.into()),
            };
            handle.update(move |s, _| {
                if let Some(note) = interactions::commit_undo_applied(&mut s.ix, result) {
                    s.set_notice(note);
                }
            });
            guard.armed = false;
        });
    } else if let Some(note) = interactions::undo_applied(&mut s.ix, editor_bridge::bridge(), ctx) {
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
            s.settings.open_apps_access();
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
                    s.clear_notice();
                    // Place-only tell — no forced decide turn required.
                    return;
                }
                let context = s.last_frontmost.clone().unwrap_or_else(|| "Ask".into());
                s.push_history(context, format!("You asked: {draft}"), false);
                // Typed question must reach the next decide turn.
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
    let t = theme::get(dark);
    let color = match key {
        "watching" | "thinking" => theme::get(dark).sherpa,
        "permission" | "mismatch" | "listening" => theme::get(dark).you,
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
                .border(1.2, theme::get(dark).sherpa.alpha(0.45))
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
                .child(text("!").font(ty::META).color(t.bg)),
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

fn icon_tool_button(
    label: &str,
    dark: bool,
    glyph: El,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let t = theme::get(dark);
    el().size(24.0, 24.0)
        .radius(5.0)
        .center()
        .role("button")
        .label(label)
        .focusable(true)
        .hover(t.hover)
        .on_press(on_press)
        .child(glyph)
}

/// Lucide Pause at 24 viewBox — thin strokes (scaled down via icon_stroke_scale).
static PAUSE_ICON: Icon = Icon {
    name: "pause",
    view: 24.0,
    body: r#"<path d="M8 5v14M16 5v14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
};

/// Lucide Play — Resume while paused.
static PLAY_ICON: Icon = Icon {
    name: "play",
    view: 24.0,
    body: r#"<path d="M8 5.5v13l11-6.5z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#,
};

/// Lucide `settings` (24 viewBox) — thin continuous gear outline.
static GEAR_ICON: Icon = Icon {
    name: "gear",
    view: 24.0,
    body: concat!(
        r#"<circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="1.75"/>"#,
        r#"<path fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/>"#,
    ),
};

/// Lucide ChevronDown at 24 — open V, never a filled ▾.
static CHEVRON_DOWN_ICON: Icon = Icon {
    name: "chevron-down",
    view: 24.0,
    body: r#"<path d="M6 9l6 6 6-6" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Lucide ChevronRight (12 viewBox) for “N earlier”.
static CHEVRON_RIGHT_ICON: Icon = Icon {
    name: "chevron-right",
    view: 12.0,
    body: r#"<path d="M4.5 2.5L8 6l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Matching 12 viewBox chevron for the expanded “Show less” history toggle.
static CHEVRON_DOWN_SM_ICON: Icon = Icon {
    name: "chevron-down-sm",
    view: 12.0,
    body: r#"<path d="M2.5 4.5L6 8l3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn pause_glyph(color: Color) -> El {
    // Match mock Lucide Pause ~13pt / 1.6 stroke (reads heavier than prior thin).
    icon(&PAUSE_ICON, 13.0).color(color).icon_stroke_scale(1.0)
}

fn play_glyph(color: Color) -> El {
    icon(&PLAY_ICON, 13.0).color(color).icon_stroke_scale(1.0)
}

fn gear_glyph(color: Color) -> El {
    icon(&GEAR_ICON, 13.0).color(color).icon_stroke_scale(0.95)
}

fn chevron_down(color: Color) -> El {
    icon(&CHEVRON_DOWN_ICON, 10.0)
        .color(color)
        .icon_stroke_scale(0.8)
}

fn chevron_right(color: Color) -> El {
    icon(&CHEVRON_RIGHT_ICON, 12.0).color(color)
}

fn history_chevron_down(color: Color) -> El {
    icon(&CHEVRON_DOWN_SM_ICON, 12.0).color(color)
}

/// Stageshow paints traffic lights into the window; headless snaps do not.
fn fidelity_traffic_lights() -> El {
    // Disclosed fixture: native-sized (12pt) macOS lights for headless snaps only.
    let (r, y, g) = theme::traffic_light_colors();
    row()
        .gap(8.0)
        .center_y()
        .child(el().size(12.0, 12.0).radius(999.0).fill(r))
        .child(el().size(12.0, 12.0).radius(999.0).fill(y))
        .child(el().size(12.0, 12.0).radius(999.0).fill(g))
        .a11y_hidden()
}

/// Approximate CSS `border-bottom: 1px dotted` (Rune has no dotted stroke).
fn dotted_underline(width: f32, color: Color) -> El {
    let mut dots = row().gap(2.0).h(2.0);
    let n = ((width / 4.0).floor() as i32).clamp(6, 48);
    for _ in 0..n {
        dots = dots.child(el().size(2.0, 1.0).fill(color));
    }
    dots
}

fn titlebar(s: &State, dark: bool, insets: ChromeInsets) -> El {
    let t = theme::get(dark);
    // Stageshow Window: title after traffic lights; toolbar = status + Pause + Settings.
    let (mark, label) = titlebar_status(s);
    let pause_label = if s.paused { "Resume" } else { "Pause" };
    let paint_lights = theme::fidelity_chrome();
    // Live: ChromeInsets.leading is the trailing edge of the traffic lights, so
    // add TITLE_AFTER_LIGHTS. Fidelity snaps paint 12pt lights at 13pt and keep
    // the mock title X (~79pt).
    let leading = titlebar_leading(paint_lights, insets);
    record_live_titlebar(paint_lights, insets);
    let mut bar = row()
        .key("portrait-titlebar")
        .w_full()
        .h(insets.height.max(TITLEBAR_H))
        .pl(leading)
        .pr(10.0)
        .center_y()
        .fill(t.panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .window_drag()
        .on_layout_any(|rect, tx: &mut Tx| {
            record_titlebar_layout(rect);
            tx.live_only();
        });
    if paint_lights {
        // pl(13)+lights(52)+pr(14) ≈ 79pt to title, matching the large-light mock.
        bar = bar.child(fidelity_traffic_lights().pr(14.0));
    }
    bar.child(text("Sherpa").font(ty::TITLE).color(t.t1).window_drag())
        .child(el().grow(1.0).window_drag())
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .mr(6.0)
                        .window_drag()
                        .child(status_mark(mark, dark))
                        .child(text(label).font(ty::META).color(t.t1).max_lines(1)),
                )
                .child(icon_tool_button(
                    pause_label,
                    dark,
                    if s.paused {
                        play_glyph(t.t2)
                    } else {
                        pause_glyph(t.t2)
                    },
                    |s| {
                        s.paused = !s.paused;
                        sync_privacy_from_toggles(s);
                        if s.paused {
                            crate::speech::speaker().stop();
                            // Pause must stop in-flight hold — TTS alone leaves mic open.
                            interactions::halt_in_flight_hold(&mut s.ix);
                        }
                    },
                ))
                .child(icon_tool_button("Settings", dark, gear_glyph(t.t2), |s| {
                    refresh_api_key_presence(s);
                    s.settings.open();
                })),
        )
}

fn place_row(s: &State, dark: bool) -> El {
    let t = theme::get(dark);
    // Underline tracks the value text (~0.55em per char for Inter 13), not a fixed 220pt slab.
    let place_chars = s.place_edit.text.chars().count().max(1) as f32;
    let place_w = (place_chars * 7.2).clamp(48.0, 280.0);
    row()
        .key("place-row")
        .w_full()
        .h(32.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .on_layout_any(|rect, tx: &mut Tx| {
            record_place_layout(rect);
            tx.live_only();
        })
        .child(
            // Mock: shrink-wrap + dotted underline; ink follows theme (light must stay visible).
            col()
                .gap(2.0)
                .child(
                    text_input(&s.place_edit, ty::TITLE)
                        .key("your-place")
                        .single_line()
                        .min_w(0.0)
                        .color(t.t1)
                        .placeholder(PLACE_PLACEHOLDER, t.t3)
                        .label(PLACE_PLACEHOLDER)
                        .on_edit(|s: &mut State| &mut s.place_edit)
                        .on_input_change(|s: &mut State, _tx| {
                            s.commit_place_edit();
                        })
                        .on_submit(|s: &mut State, _tx| {
                            s.commit_place_edit();
                        }),
                )
                .child(dotted_underline(place_w, t.hair2)),
        )
}

fn one_liner_row(index: usize, who: HistoryWho, text_body: &str, expanded: bool, dark: bool) -> El {
    let t = theme::get(dark);
    let who_color = match who {
        HistoryWho::You => t.you,
        HistoryWho::Sherpa => t.sherpa,
    };
    let mut line = text(text_body)
        .font(ty::ROW)
        .color(t.t2)
        .grow(1.0)
        .min_w(0.0);
    if !expanded {
        line = line.max_lines(1);
    }
    let mut row_el = row()
        .w_full()
        .px(14.0)
        .gap(6.0)
        .center_y()
        .role("button")
        .label(text_body)
        .focusable(true)
        .on_press(move |s: &mut State| {
            s.history_row_expanded = if s.history_row_expanded == Some(index) {
                None
            } else {
                Some(index)
            };
        })
        .child(text(who.label()).font(ty::META).color(who_color).w(52.0))
        .child(line);
    if expanded {
        row_el = row_el.min_h(30.0).py(4.0);
    } else {
        row_el = row_el.h(30.0);
    }
    row_el
}

/// Shared expand/collapse control: same x/y, hit target, and chevron slot.
fn history_toggle(expanded: bool, hidden: usize, dark: bool) -> El {
    let t = theme::get(dark);
    let label = if expanded {
        "Show less".to_string()
    } else {
        format!("{hidden} earlier")
    };
    let chevron = if expanded {
        history_chevron_down(t.t2)
    } else {
        chevron_right(t.t2)
    };
    row()
        .w_full()
        .h(26.0)
        .px(8.0)
        .child(
            el().w_full()
                .h_full()
                .px(6.0)
                .radius(5.0)
                .role("button")
                .label(label.clone())
                .focusable(true)
                .hover(t.hover)
                .key("history-toggle")
                .on_press(|s: &mut State| {
                    toggle_history_expanded(s);
                })
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .gap(4.0)
                        .center_y()
                        .child(chevron)
                        .child(text(label).font(ty::META).color(t.t2)),
                ),
        )
}

fn thread_panel(s: &State, dark: bool) -> El {
    let t = theme::get(dark);
    let vm = thread_view_model(
        &s.history,
        s.history_expanded,
        s.notice.as_deref(),
        s.paused,
        s.ix.open.is_some(),
    );
    // Mock thread sits ~2–3px higher; keep top padding tight.
    let mut thread = col().w_full().grow(1.0).pt(2.0).pb(4.0);

    if vm.earlier_hidden > 0 {
        thread = thread.child(history_toggle(false, vm.earlier_hidden, dark));
    } else if s.history_expanded && s.history.len() > HISTORY_COLLAPSED_VISIBLE + 1 {
        thread = thread.child(history_toggle(true, 0, dark));
    }

    for (i, (who, line)) in vm.one_liners.iter().enumerate() {
        let expanded = s.history_row_expanded == Some(i);
        thread = thread.child(one_liner_row(i, *who, line, expanded, dark));
    }

    let jump_dup =
        s.ix.jump_notice
            .as_deref()
            .is_some_and(|j| s.notice.as_deref() == Some(j));
    if let Some(notice) = s.notice.as_deref() {
        if !jump_dup {
            thread = thread.child(
                el().w_full()
                    .px(14.0)
                    .py(10.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                    .fill(t.hover)
                    .child(body_copy(notice, t.t1).max_lines(10)),
            );
        }
    } else if let Some(empty) = vm.empty_copy {
        thread = thread.child(
            el().w_full()
                .px(14.0)
                .py(10.0)
                .child(body_copy(empty, t.text_secondary).max_lines(8)),
        );
    }

    // Push the open card to the bottom of the thread so the composer sits tight under it.
    // Applied fidelity snaps at content height (387pt) with the diff kept, so this
    // grow collapses and the card stays packed above the composer.
    if s.ix.open.is_some() || vm.open_sherpa.is_some() || s.notice.is_some() {
        thread = thread.child(el().grow(1.0).min_h(0.0));
    }

    if let Some(card) = s.ix.open.as_ref() {
        thread = thread.child(open_card_panel(s, card, dark));
    }

    thread
}

fn kbd_chip(label: &str, dark: bool) -> El {
    kbd_chip_on(label, dark, false)
}

fn kbd_chip_on(label: &str, dark: bool, on_filled: bool) -> El {
    let t = theme::get(dark);
    // Solid hairline keycap (decision: no dashed border in Rune El).
    let (fg, stroke) = if on_filled {
        (t.bg.alpha(0.8), t.bg.alpha(0.45))
    } else {
        (t.t2, t.hair2)
    };
    el().h(18.0)
        .px(5.0)
        .mx(6.0)
        .radius(4.0)
        .border(1.0, stroke)
        .child(text(label).font(ty::KBD).color(fg))
}

fn action_chip_with_key(
    label: &str,
    key: Option<&str>,
    dark: bool,
    filled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    action_chip_with_key_enabled(label, key, dark, filled, true, on_press)
}

fn action_chip_with_key_enabled(
    label: &str,
    key: Option<&str>,
    dark: bool,
    filled: bool,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    let t = theme::get(dark);
    // Allow = filled primary (t1 on bg). Other actions = quiet text buttons.
    let fg = if !enabled {
        t.t3
    } else if filled {
        t.bg
    } else {
        t.t2
    };
    let mut row_el = row()
        .gap(0.0)
        .center_y()
        .child(text(label).font(ty::META).color(fg));
    if let Some(k) = key {
        row_el = row_el.child(kbd_chip_on(k, dark, filled && enabled));
    }
    let chip = if filled {
        // Match mock `.p-allow` height (26).
        el().h(26.0)
            .px(9.0)
            .radius(6.0)
            .fill(if enabled { t.t1 } else { t.hair2 })
    } else {
        el().h(24.0).px(6.0).radius(5.0)
    };
    let mut chip = chip
        .role("button")
        .label(label)
        .focusable(enabled)
        .child(row_el);
    if enabled {
        chip = chip.on_press(on_press);
    }
    chip
}

fn tag_chip(label: &str, dark: bool) -> El {
    let t = theme::get(dark);
    // Mock `.p-tag` for Edit request is Inter only (no chevron). Comment tags use speak_tag_button.
    el().h(20.0)
        .px(7.0)
        .radius(4.0)
        .border(1.0, t.hair2)
        .center_y()
        .child(text(label).font(ty::TAG).color(t.t1))
}

fn speak_tag_button(tag: SpeakTag, dark: bool) -> El {
    let t = theme::get(dark);
    let label = tag.label();
    el().h(20.0)
        .px(7.0)
        .radius(4.0)
        .border(1.0, t.hair2)
        .center_y()
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(|s: &mut State| {
            s.ix.interrupt_menu_open = !s.ix.interrupt_menu_open;
        })
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(text(label).font(ty::TAG).color(t.t1))
                .child(chevron_down(t.t2)),
        )
}

fn edit_preview_copy(proposal: &editor_bridge::EditProposal) -> String {
    let rationale = proposal.rationale.trim();
    let scope = proposal.scope.trim();
    match (rationale.is_empty(), scope.is_empty()) {
        (true, true) => format!("Edits line {} in {}.", proposal.line, proposal.file),
        (true, false) => scope.to_string(),
        (false, true) => rationale.to_string(),
        (false, false) => {
            if rationale.ends_with('.') {
                format!("{rationale} {scope}")
            } else {
                format!("{rationale}. {scope}")
            }
        }
    }
}

fn diff_box(before: &str, after: &str, dark: bool) -> El {
    let t = theme::get(dark);
    // Mock: inset hair2 box; removed line dimmed with − (no strike-through — fidelity decision).
    col()
        .w_full()
        .radius(6.0)
        .border(1.0, t.hair2)
        .child(
            row()
                .w_full()
                .min_h(24.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .fill(t.hover)
                .child(text("−").font(ty::MONO).color(t.t2).w(8.0))
                .child(
                    text(before)
                        .font(ty::MONO)
                        .color(t.t3)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        )
        .child(
            row()
                .w_full()
                .min_h(24.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(text("+").font(ty::MONO).color(t.t2).w(8.0))
                .child(
                    text(after)
                        .font(ty::MONO)
                        .color(t.t1)
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                ),
        )
}

fn open_card_panel(s: &State, card: &OpenCard, dark: bool) -> El {
    let t = theme::get(dark);
    let mut open_col = col().w_full().gap(6.0);

    match card {
        OpenCard::Comment {
            body,
            tag,
            line_ref,
            has_attention,
        } => {
            let mut meta_row = row()
                .w_full()
                .gap(8.0)
                .center_y()
                .h(20.0)
                .child(text("Sherpa").font(ty::META).color(t.sherpa));
            if tag.offers_interrupt_menu() {
                meta_row = meta_row.child(speak_tag_button(*tag, dark));
            } else {
                meta_row = meta_row.child(tag_chip(tag.label(), dark));
            }
            if let Some((file, line)) = line_ref {
                meta_row = meta_row.child(
                    text(format!("{file}:{line}"))
                        .font(ty::MONO)
                        .color(t.sherpa),
                );
            } else if *has_attention {
                meta_row = meta_row.child(el().size(8.0, 8.0).radius(999.0).fill(t.sherpa));
            }
            open_col = open_col
                .child(meta_row)
                .child(body_copy(body, t.t1).max_lines(12));

            if s.ix.interrupt_menu_open && tag.offers_interrupt_menu() {
                open_col = open_col.child(interrupt_menu(dark));
            }

            // Mock `.p-acts` pulls left so action text lines up with the body.
            // Show line is hidden when the comment has no line attached (never a no-op).
            let mut acts = row().w_full().gap(4.0).center_y().ml(-6.0);
            if interactions::open_has_line(Some(card)) {
                acts = acts.child(action_chip_with_key(
                    "Show line",
                    Some(crate::hotkeys::SHOW_LINE_KEY),
                    dark,
                    false,
                    action_show_line,
                ));
            }
            if s.ix.jump_back.as_ref().and_then(|j| j.was_line).is_some() {
                let back_n =
                    s.ix.jump_back
                        .as_ref()
                        .and_then(|j| j.was_line)
                        .unwrap_or(0);
                let back_label = format!("Back to Ln {back_n}");
                // Same quiet text-button chrome / baseline as Show line + Dismiss.
                acts = acts.child(action_chip_with_key(
                    back_label.as_str(),
                    None,
                    dark,
                    false,
                    action_back_from_jump,
                ));
            }
            acts = acts.child(action_chip_with_key(
                "Dismiss",
                Some(crate::hotkeys::DISMISS_KEY),
                dark,
                false,
                action_dismiss_or_decline,
            ));
            open_col = open_col.child(acts);
            if let Some(notice) = s.ix.jump_notice.as_deref() {
                let color = if editor_bridge::notice_needs_accessibility(notice) {
                    t.you
                } else {
                    t.t3
                };
                open_col = open_col.child(muted_line(notice, color));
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
                        .h(20.0)
                        .child(text("Sherpa").font(ty::META).color(t.sherpa))
                        .child(tag_chip("Edit request", dark))
                        .child(
                            text(format!("{}:{}", proposal.file, proposal.line))
                                .font(ty::MONO)
                                .color(t.sherpa),
                        ),
                )
                .child(
                    // Mock `.p-body` is two 18.85pt lines; keep that card height so the
                    // bottom-packed edit still stays aligned.
                    body_copy(edit_preview_copy(proposal), t.t1).min_h(42.0),
                )
                .child(diff_box(&proposal.before, &proposal.after, dark))
                .child({
                    let allow_on = interactions::allow_is_available(&s.ix);
                    row()
                        .w_full()
                        .h(24.0)
                        .gap(4.0)
                        .center_y()
                        .child(action_chip_with_key_enabled(
                            "Allow",
                            Some(crate::hotkeys::ALLOW_KEY),
                            dark,
                            true,
                            allow_on,
                            action_allow_edit,
                        ))
                        .child(action_chip_with_key_enabled(
                            "Decline",
                            Some(crate::hotkeys::DISMISS_KEY),
                            dark,
                            false,
                            allow_on,
                            action_dismiss_or_decline,
                        ))
                        .child(el().grow(1.0))
                        .child(action_chip_with_key(
                            "Show line",
                            Some(crate::hotkeys::SHOW_LINE_KEY),
                            dark,
                            false,
                            action_show_line,
                        ))
                });
            if let Some(notice) = s.ix.jump_notice.as_deref() {
                let color = if editor_bridge::notice_needs_accessibility(notice) {
                    t.you
                } else {
                    t.t3
                };
                open_col = open_col.child(muted_line(notice, color));
            }
            if let Some(note) = allow_note.as_deref() {
                open_col = open_col.child(muted_line(note, t.t3));
            }
        }
        OpenCard::Applied {
            line,
            file,
            note: _,
            before,
            after,
        } => {
            let undo_on = interactions::undo_is_available(&s.ix);
            open_col = open_col
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .h(20.0)
                        .child(text("Sherpa").font(ty::META).color(t.sherpa))
                        .child(tag_chip("Applied", dark))
                        .child(
                            text(format!("{file}:{line}"))
                                .font(ty::MONO)
                                .color(t.sherpa),
                        ),
                )
                .child(diff_box(before, after, dark))
                .child(
                    // Mock `.p-acts` margin-top 8. Extra 6pt here is offset by a
                    // shorter Applied bottom pad so the card stays packed.
                    row()
                        .w_full()
                        .h(24.0)
                        .mt(8.0)
                        .gap(4.0)
                        .center_y()
                        .ml(-6.0)
                        .child(action_chip_enabled(
                            "Undo",
                            dark,
                            undo_on,
                            action_undo_applied,
                        ))
                        .child(el().grow(1.0)),
                );
        }
    }

    // Applied Undo uses mt(8) on top of the 6pt column gap. Drop 6pt of bottom
    // pad so the packed card hairline stays on the mock (~y=198).
    let (pt, pb) = match card {
        OpenCard::Applied { .. } => (9.0, 6.0),
        _ => (9.0, 11.0),
    };
    el().w_full()
        .px(14.0)
        .pt(pt)
        .pb(pb)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .fill(t.hover)
        .child(open_col)
}

fn interrupt_menu(dark: bool) -> El {
    let t = theme::get(dark);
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
                .font(ty::META)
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
                    theme::get(dark).sherpa.alpha(0.18)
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
                                .font(ty::META)
                                .color(theme::get(dark).sherpa)
                                .w(14.0),
                        )
                        .child(text(label).font(ty::META).color(t.text)),
                ),
        );
    }
    menu
}

fn muted_line(content: impl Into<String>, color: Color) -> El {
    text(content.into())
        .font(ty::META)
        .color(color)
        .max_lines(4)
}

fn composer(s: &State, dark: bool) -> El {
    let t = theme::get(dark);
    if s.paused {
        return row()
            .h(40.0)
            .mx(10.0)
            .mt(6.0)
            .mb(10.0)
            .px(12.0)
            .center_y()
            .radius(7.0)
            .border(1.0, t.hair2)
            .child(text("Paused").font(ty::BODY).color(t.t3));
    }
    let modality = prefs::current().input_modality;
    let draft_nonempty = !s.ask_draft.text.trim().is_empty();
    let mode = interactions::composer_mode(modality, &s.ix, draft_nonempty);

    match mode {
        ComposerMode::Listening { heard } => row()
            .h(40.0)
            .mx(10.0)
            .mt(6.0)
            .mb(10.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(7.0)
            .border(1.0, t.you)
            .child(
                text(heard)
                    .font(ty::ROW)
                    .color(t.t1)
                    .grow(1.0)
                    .min_w(0.0)
                    .max_lines(1),
            )
            .child(
                text("Release to send · esc cancels")
                    .font(ty::HOLD)
                    .color(t.t3)
                    .max_lines(1),
            ),
        ComposerMode::DemoListening { heard } => row()
            .h(40.0)
            .mx(10.0)
            .mt(6.0)
            .mb(10.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(7.0)
            .border(1.0, t.you)
            .child(
                text(format!("Demo: {heard}"))
                    .font(ty::ROW)
                    .color(t.t1)
                    .grow(1.0)
                    .min_w(0.0)
                    .max_lines(1),
            )
            .child(
                text("Release — does not send")
                    .font(ty::META)
                    .color(t.t3)
                    .max_lines(1),
            ),
        ComposerMode::Typing {
            show_hold_hint,
            hold_hint: _,
        } => {
            let mut row_el = row()
                .h(40.0)
                .mx(10.0)
                .mt(6.0)
                .mb(10.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .radius(7.0)
                .border(1.0, t.hair2)
                .child(
                    text_input(&s.ask_draft, ty::BODY)
                        .key("ask-draft")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .color(t.t1)
                        .placeholder(ASK_PLACEHOLDER, t.t3)
                        .label("Ask Sherpa")
                        .on_edit(|s: &mut State| &mut s.ask_draft)
                        .on_submit(|s: &mut State, _tx| {
                            queue_ask(s);
                        }),
                );
            if show_hold_hint {
                row_el = row_el.child(
                    row()
                        .gap(0.0)
                        .center_y()
                        .child(text("Hold").font(ty::META).color(t.t3))
                        .child(kbd_chip("Right ⌥", dark))
                        .child(text("to talk").font(ty::META).color(t.t3)),
                );
            }
            row_el
        }
    }
}

fn visible_hook_banner(s: &State) -> Option<crate::hook_health::HookBanner> {
    if s.paused {
        return None;
    }
    if let Some(preview) = s.hook_banner_preview {
        return Some(preview);
    }
    if cfg!(test) || crate::hook_health::scene_snap() {
        // Unit tests never install the live tap; `--scene` stills ignore host TCC.
        return None;
    }
    crate::hook_health::HookHealth::live().portrait_banner()
}

/// Lucide CircleAlert — error mark sized to the banner body (13pt).
static ERROR_ICON: Icon = Icon {
    name: "circle-alert",
    view: 24.0,
    body: concat!(
        r#"<circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="1.75"/>"#,
        r#"<path d="M12 8v4" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
        r#"<path d="M12 16h.01" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
    ),
};

fn error_glyph(color: Color) -> El {
    icon(&ERROR_ICON, HOOK_ICON)
        .color(color)
        .icon_stroke_scale(1.0)
}

/// Mock `.p-hook` / `.p-hook-acts` spacing. Action chip text lines up with the
/// message because the chip's 6pt pad sits left of the message column.
const HOOK_PAD_X: f32 = 14.0;
const HOOK_PAD_TOP: f32 = 10.0;
const HOOK_PAD_BOTTOM: f32 = 8.0;
const HOOK_ICON: f32 = 13.0;
const HOOK_ICON_GAP: f32 = 8.0;
const HOOK_ICON_MT: f32 = 3.0;
const HOOK_ACTION_GAP: f32 = 8.0;
const HOOK_ACTION_CHIP_PAD: f32 = 6.0;
const HOOK_MESSAGE_X: f32 = HOOK_PAD_X + HOOK_ICON + HOOK_ICON_GAP;
const HOOK_ACTION_X: f32 = HOOK_MESSAGE_X - HOOK_ACTION_CHIP_PAD;

fn hook_banner_panel(banner: crate::hook_health::HookBanner, dark: bool) -> El {
    let t = theme::get(dark);
    let action = banner.action;
    col()
        .key("hook-banner")
        .w_full()
        .fill(t.error_soft)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .on_layout_any(|rect, tx: &mut Tx| {
            record_banner_layout(rect);
            tx.live_only();
        })
        .child(
            row()
                .w_full()
                .px(HOOK_PAD_X)
                .pt(HOOK_PAD_TOP)
                .gap(HOOK_ICON_GAP)
                .items_start()
                .child(error_glyph(t.error).mt(HOOK_ICON_MT))
                .child(body_copy(banner.hint, t.error).grow(1.0).min_w(0.0)),
        )
        .child(
            // Mock `.p-hook-acts { margin: 8px 0 0 15px }` plus 14pt banner pad.
            // Pull the chip left by its pad so "Open System Settings" shares the
            // message text's left edge, with a clear gap above the action.
            row()
                .w_full()
                .pl(HOOK_ACTION_X)
                .pr(HOOK_PAD_X)
                .pt(HOOK_ACTION_GAP)
                .pb(HOOK_PAD_BOTTOM)
                .gap(4.0)
                .center_y()
                .flex_wrap()
                .child(
                    // Mock `.p3 button` centers the 12px label in the 24pt chip.
                    action_chip(action.label(), dark, move |s| {
                        crate::hook_health::apply_banner_action(action, &s.settings);
                    })
                    .center_y(),
                ),
        )
        .label(banner.hint)
}

/// Headless `--scene edit-request` still: write-with-permission card (not Applied).
pub fn scene_edit_request(s: &mut State) {
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.notice = None;
    s.place_edit = TextEdit::new("Day 7 · part 2, J as joker");
    s.place_user_set = true;
    // Match mock edit still: 3 earlier + two Sherpa one-liners + "Can you fix that?"
    s.history = vec![
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Read stdin lines in OCaml".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "In_channel.input_lines stdin (OCaml 5.1+) returns a string list.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Split a line on spaces".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "String.split_on_char ' ' gives a list; match it as …".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "Part 1 passes. Part 2: J is wild, only strength changes.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Can you fix that?".into(),
            attention: false,
        },
    ];
    s.offer_edit_request(editor_bridge::EditProposal {
        file: "day07.ml".into(),
        line: 8,
        rationale: "Change the branch to return compare s1 s2 so List.sort gets an int.".into(),
        scope: "This edits line 8 only.".into(),
        before: "if s1 <> s2 then b1".into(),
        after: "if s1 <> s2 then compare s1 s2".into(),
    });
}

/// Headless `--scene applied` still: drive real Allow → Applied via a recording bridge.
pub fn scene_applied(s: &mut State) {
    scene_edit_request(s);
    s.last_editor_pid = Some(4242);
    s.paused = false;
    static SCENE_BRIDGE: std::sync::OnceLock<editor_bridge::RecordingEditorBridge> =
        std::sync::OnceLock::new();
    let bridge = SCENE_BRIDGE.get_or_init(|| {
        editor_bridge::RecordingEditorBridge::new(1)
            .with_open_file("day07.ml")
            .with_line(8, "if s1 <> s2 then b1")
    });
    editor_bridge::set_bridge_override(Some(bridge));
    action_allow_edit(s);
    s.notice = None;
}

/// Headless `--scene show-line` still: drive real `action_show_line` via a recording bridge.
pub fn scene_show_line(s: &mut State) {
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    // Synthetic pid for the recording bridge — real path uses last allowlisted editor.
    s.last_editor_pid = Some(4242);
    s.paused = false;
    s.notice = None;
    s.place_edit = TextEdit::new("Day 7 · part 2, J as joker");
    s.place_user_set = true;
    // Same density as populated → “2 earlier” with 3 visible one-liners under the open card.
    s.history = vec![
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Read stdin lines in OCaml".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "In_channel.input_lines stdin (OCaml 5.1+) returns a string list.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Split a line on spaces".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "String.split_on_char ' ' gives a list; match it as …".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "Part 1 passes. Part 2: J is wild, only strength changes.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "Line 8 returns b1, the bid. List.sort needs a negative, zero or positive int from compare_hands.".into(),
            attention: true,
        },
    ];
    s.ix = InteractionState::from_history_tail(
        "Line 8 returns b1, the bid. List.sort needs a negative, zero or positive int from compare_hands.",
        true,
        SpeakTag::Mistake,
    );
    scene_attach_mistake_ref(&mut s.ix);
    // Real action path — recording bridge starts at line 13 so Back + notice are genuine.
    static SCENE_BRIDGE: std::sync::OnceLock<editor_bridge::RecordingEditorBridge> =
        std::sync::OnceLock::new();
    let bridge = SCENE_BRIDGE
        .get_or_init(|| editor_bridge::RecordingEditorBridge::new(13).with_open_file("day07.ml"));
    editor_bridge::set_bridge_override(Some(bridge));
    action_show_line(s);
    // Leave override installed for the snap process lifetime.
    s.notice = None;
    s.ix.jump_notice = None;
}

/// Headless `--scene paused` still: Play + Resume, composer Paused, open card kept.
pub fn scene_paused(s: &mut State) {
    scene_populated(s);
    s.paused = true;
    s.privacy = PrivacyStatus::Paused;
    s.notice = None;
}

/// Headless `--scene missing-key` still.
pub fn scene_missing_key(s: &mut State) {
    scene_populated(s);
    s.api_key_present = false;
    s.set_notice(ASK_MISSING_KEY);
}

/// Headless `--scene network` still.
pub fn scene_network(s: &mut State) {
    scene_populated(s);
    s.set_notice(NETWORK_FAILED);
}

/// Headless `--scene capture` still.
pub fn scene_capture(s: &mut State) {
    scene_populated(s);
    s.set_notice(CAPTURE_FAILED);
}

/// Headless `--scene populated-expanded` still: same fixture with history open.
pub fn scene_populated_expanded(s: &mut State) {
    scene_populated(s);
    s.history_expanded = true;
}

/// Headless `--scene debug` still: populated portrait plus the live debug strip.
pub fn scene_debug(s: &mut State) {
    scene_populated(s);
    s.debug_preview = true;
    s.debug_expanded = true;
    s.debug = crate::debug::scene_snapshot();
}

/// Headless `--scene os-hook` still: Input Monitoring banner on the populated portrait.
pub fn scene_os_hook(s: &mut State) {
    scene_populated(s);
    s.hook_banner_preview = Some(crate::hook_health::HookBanner::input_missing());
}

/// Headless `--scene screen-recording` still: Screen Recording banner on the populated portrait.
pub fn scene_screen_recording(s: &mut State) {
    scene_populated(s);
    s.privacy = PrivacyStatus::NeedsPermission;
    s.hook_banner_preview = Some(crate::hook_health::HookBanner::screen_missing());
}

/// Headless `--scene populated` still: mock thread density (history + open Mistake).
pub fn scene_populated(s: &mut State) {
    s.privacy = PrivacyStatus::Watching;
    s.last_frontmost = Some("Zed".into());
    s.notice = None;
    s.place_edit = TextEdit::new("Day 7 · part 2, J as joker");
    s.place_user_set = true;
    s.history = vec![
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Read stdin lines in OCaml".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "In_channel.input_lines stdin (OCaml 5.1+) returns a string list.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Ask".into(),
            body: "You asked: Split a line on spaces".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "String.split_on_char ' ' gives a list; match it as …".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "Part 1 passes. Part 2: J is wild, only strength changes.".into(),
            attention: false,
        },
        HistoryEntry {
            context: "Zed".into(),
            body: "Line 8 returns b1, the bid. List.sort needs a negative, zero or positive int from compare_hands.".into(),
            attention: true,
        },
    ];
    s.ix = InteractionState::from_history_tail(
        "Line 8 returns b1, the bid. List.sort needs a negative, zero or positive int from compare_hands.",
        true,
        SpeakTag::Mistake,
    );
    scene_attach_mistake_ref(&mut s.ix);
}

/// Mock stills put the line ref in a separate chip, not in the body sentence.
fn scene_attach_mistake_ref(ix: &mut InteractionState) {
    if let Some(OpenCard::Comment { line_ref, .. }) = ix.open.as_mut() {
        *line_ref = Some(("day07.ml".into(), 8));
    }
}

/// Headless `--scene voice-honest` still: mic needs permission (amber).
pub fn scene_voice_honest(s: &mut State) {
    prefs::update(|p| p.input_modality = prefs::InputModality::VoiceAndTyping);
    scene_populated(s);
    s.set_notice("Needs Microphone — allow Sherpa, then hold Right ⌥ again.");
}

/// Headless `--scene voice-demo` still: labelled demo listening (never sends).
pub fn scene_voice_demo(s: &mut State) {
    prefs::update(|p| p.input_modality = prefs::InputModality::VoiceAndTyping);
    scene_populated(s);
    s.ix.listening = true;
    s.ix.demo_preview = true;
    s.ix.stt_active = false;
    s.ix.heard = "Sort by a custom comparison".into();
    s.notice = None;
}

/// Headless `--scene voice-listening` still: real listening composer (mock match).
pub fn scene_voice_listening(s: &mut State) {
    prefs::update(|p| p.input_modality = prefs::InputModality::VoiceAndTyping);
    scene_populated(s);
    s.ix.listening = true;
    s.ix.demo_preview = false;
    s.ix.stt_active = true;
    s.ix.heard = "Sort by a custom comparison".into();
    // Keep the Mistake open card — listening chrome is composer-only (+ titlebar status).
    s.notice = None;
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = prefs::appearance().is_dark(cx.system_dark());
    let t = theme::get(dark);
    let insets = cx.chrome_insets();
    record_live_history(s);
    let banner = visible_hook_banner(s);
    record_layout_chrome(insets, banner.is_some());
    {
        static LAST_BANNER: Mutex<Option<&'static str>> = Mutex::new(None);
        let wire = banner.map(|b| b.kind.wire());
        let mut last = LAST_BANNER.lock().unwrap_or_else(|e| e.into_inner());
        if *last != wire {
            if let Some(kind) = wire {
                eprintln!("sherpa: portrait hook banner {kind}");
            }
            *last = wire;
        }
    }

    // Banner sits directly under the titlebar and pushes place / thread / composer down.
    let mut body = col().w_full().grow(1.0);
    if let Some(banner) = banner {
        body = body.child(hook_banner_panel(banner, dark));
    }
    body = body.child(place_row(s, dark));
    body = body.child(thread_panel(s, dark));
    if debug_chrome_visible(s) {
        body = body.child(debug_strip(s, dark));
    }
    body = body.child(composer(s, dark));

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(titlebar(s, dark, insets))
        .child(body)
}

fn debug_chrome_visible(s: &State) -> bool {
    s.debug_preview || crate::debug::enabled()
}

fn debug_strip(s: &State, dark: bool) -> El {
    let t = theme::get(dark);
    let snap = if s.debug_preview {
        s.debug.clone()
    } else {
        crate::debug::with_live_overlays(s.debug.clone())
    };
    let vm = crate::debug::view_model(&snap);
    let expanded = s.debug_expanded;
    let chevron = if expanded {
        chevron_down(t.t3)
    } else {
        chevron_right(t.t3)
    };
    let header = el()
        .w_full()
        .h(26.0)
        .px(14.0)
        .role("button")
        .label(if expanded { "Hide debug" } else { "Show debug" })
        .focusable(true)
        .on_press(|s: &mut State| {
            s.debug_expanded = !s.debug_expanded;
        })
        .child(
            row()
                .w_full()
                .h_full()
                .gap(6.0)
                .center_y()
                .child(chevron)
                .child(text("Debug").font(ty::META).color(t.t2))
                .child(el().grow(1.0))
                .child(
                    text(if expanded {
                        String::new()
                    } else {
                        vm.summary.clone()
                    })
                    .font(ty::MONO)
                    .color(t.t3)
                    .max_lines(1),
                ),
        );
    let mut strip = col()
        .w_full()
        .fill(t.panel)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(header);
    if expanded {
        strip = strip
            .child(debug_row("Focused", &vm.focused, dark))
            .child(debug_row("Interrupt", &vm.interrupt, dark))
            .child(debug_row("Events", &vm.events, dark))
            .child(debug_row("Window", &vm.window, dark))
            .child(debug_row("Gate", &vm.gate, dark))
            .child(debug_row("Judge", &vm.judge, dark));
    }
    strip
}

fn debug_row(label: &str, value: &str, dark: bool) -> El {
    let t = theme::get(dark);
    row()
        .w_full()
        .h(18.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .child(text(label).font(ty::MONO).color(t.t3).w(64.0))
        .child(
            text(value)
                .font(ty::MONO)
                .color(t.t2)
                .max_lines(1)
                .grow(1.0)
                .min_w(0.0),
        )
}

#[cfg(test)]
mod tests {
    //! Features: F1 portrait chrome; SHE-15 overflow copy stays wrappable; Ask Sherpa.
    use super::*;
    use crate::prefs::CoachMode;

    fn sample_state() -> State {
        State {
            paused: false,
            always_on_top: false,
            privacy: PrivacyStatus::Idle,
            notice: Some(FIRST_RUN_COPY.into()),
            history: Vec::new(),
            history_expanded: false,
            history_row_expanded: None,
            place_edit: TextEdit::new(""),
            place_prompted: false,
            place_user_set: false,
            ask_draft: blank_ask_draft(),
            api_key_present: false,
            api_key_source: None,
            last_frontmost: None,
            last_editor_pid: None,
            ix: InteractionState::default(),
            attention: None,
            window: Arc::new(Mutex::new(None)),
            flags: Arc::new(ControlFlags::default()),
            tray: StatusTray::new(),
            settings: SettingsBridge::new(),
            debug: crate::debug::DebugSnapshot::default(),
            debug_expanded: true,
            debug_preview: false,
            hook_banner_preview: None,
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
        let collapsed = thread_view_model(&history, false, None, false, true);
        assert_eq!(collapsed.earlier_hidden, 2);
        assert_eq!(collapsed.one_liners.len(), 3);
        assert_eq!(
            collapsed.open_sherpa.as_deref(),
            Some("Line 8 returns the bid.")
        );
        assert!(collapsed.open_attention);
        assert_eq!(history_who(&history[0]), HistoryWho::You);
        assert_eq!(history_who(&history[1]), HistoryWho::Sherpa);

        let expanded = thread_view_model(&history, true, None, false, true);
        assert_eq!(expanded.earlier_hidden, 0);
        assert_eq!(expanded.one_liners.len(), 5);

        let dismissed = thread_view_model(&history, false, None, false, false);
        assert!(dismissed.open_sherpa.is_none());
        assert_eq!(
            dismissed.one_liners.last().map(|(_, line)| line.as_str()),
            Some("Line 8 returns the bid.")
        );
    }

    #[test]
    fn dismiss_and_decline_clear_the_open_card() {
        let mut s = sample_state();
        s.history = vec![HistoryEntry {
            context: "Zed".into(),
            body: "Line 8 returns the bid.".into(),
            attention: true,
        }];
        s.ix =
            InteractionState::from_history_tail("Line 8 returns the bid.", true, SpeakTag::Mistake);
        action_dismiss_or_decline(&mut s);
        assert!(s.ix.open.is_none());
        let vm = thread_view_model(&s.history, false, None, false, s.ix.open.is_some());
        assert!(vm.open_sherpa.is_none());

        s.offer_edit_request(editor_bridge::EditProposal {
            file: "day07.ml".into(),
            line: 8,
            rationale: "Return compare.".into(),
            scope: "This edits line 8 only.".into(),
            before: "if s1 <> s2 then b1".into(),
            after: "if s1 <> s2 then compare s1 s2".into(),
        });
        action_dismiss_or_decline(&mut s);
        assert!(s.ix.open.is_none());
    }

    #[test]
    fn edit_preview_uses_proposal_rationale_not_demo_copy() {
        let proposal = editor_bridge::EditProposal {
            file: "auth.rs".into(),
            line: 41,
            rationale: "Return the token before the handler runs.".into(),
            scope: "This edits line 41 only.".into(),
            before: "let token = load();\nvalidate(token)".into(),
            after: "let token = load()?;\nvalidate(token)".into(),
        };
        let copy = edit_preview_copy(&proposal);
        assert!(copy.contains("Return the token before the handler runs."));
        assert!(copy.contains("This edits line 41 only."));
        assert!(!copy.contains("List.sort"));
        assert!(!copy.contains("compare s1 s2"));
    }

    #[test]
    fn titlebar_leading_clears_traffic_lights() {
        // macOS 26 lights: 14pt on a 23pt pitch from x=16, so leading ends at 76.
        assert_eq!(title_after_lights(76.0), 88.0);
        assert_eq!(title_after_lights(0.0), TITLE_LEADING_FALLBACK);
        assert!(title_after_lights(76.0) - 76.0 >= TITLE_AFTER_LIGHTS);
    }

    #[test]
    fn history_toggle_expands_then_collapses() {
        let mut s = sample_state();
        scene_populated(&mut s);
        s.history_expanded = false;
        assert_eq!(history_toggle_label(&s).as_deref(), Some("2 earlier"));
        assert!(toggle_history_expanded(&mut s));
        assert!(s.history_expanded);
        assert_eq!(history_toggle_label(&s).as_deref(), Some("Show less"));
        assert!(toggle_history_expanded(&mut s));
        assert!(!s.history_expanded);
        assert_eq!(history_toggle_label(&s).as_deref(), Some("2 earlier"));
    }

    #[test]
    fn debug_chrome_stays_off_unless_preview_or_enabled() {
        let mut s = sample_state();
        assert!(!s.debug_preview);
        assert!(!crate::prefs::Prefs::default().debug_mode);
        assert!(!crate::debug::enabled_from(false, false));
        assert!(crate::debug::enabled_from(true, false));
        assert!(crate::debug::enabled_from(false, true));
        s.debug_preview = true;
        s.debug = crate::debug::scene_snapshot();
        assert!(debug_chrome_visible(&s));
        let vm = crate::debug::view_model(&s.debug);
        assert_eq!(vm.focused, "Zed · watched");
        assert!(!vm.focused.to_ascii_lowercase().contains("front"));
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
    fn os_hook_banner_copy_is_blocking_error_and_never_frontmost() {
        let banner = crate::hook_health::HookBanner::input_missing();
        assert_eq!(
            banner.hint,
            "Turn on Input Monitoring for Sherpa in System Settings → Privacy & Security."
        );
        assert_eq!(banner.action.label(), "Open System Settings");
        let combined = crate::hook_health::HookBanner::combined(false, false);
        assert_eq!(combined.action.label(), "Open Apps & Access");
        let blob = format!("{} {}", banner.hint, combined.hint).to_ascii_lowercase();
        assert!(!blob.contains("frontmost"));
        assert!(!blob.contains("in front"));
        let mut s = sample_state();
        scene_populated(&mut s);
        s.hook_banner_preview = Some(banner);
        assert_eq!(
            visible_hook_banner(&s).map(|b| b.kind),
            Some(crate::hook_health::BannerKind::InputMissing)
        );
        scene_screen_recording(&mut s);
        assert_eq!(
            visible_hook_banner(&s).map(|b| b.kind),
            Some(crate::hook_health::BannerKind::ScreenMissing)
        );
        let (mark, label) = titlebar_status(&s);
        assert_eq!(mark, "watching");
        assert_eq!(label, "Watching Zed");
        assert!(!label.contains("Screen Recording"));
    }

    #[test]
    fn healthy_hooks_give_the_banner_zero_height() {
        let (banner_y, place_y, banner_h) = portrait_stack(TITLEBAR_H, 0.0);
        assert_eq!(banner_h, 0.0);
        assert_eq!(banner_y, TITLEBAR_H);
        assert_eq!(place_y, TITLEBAR_H);
        let mut s = sample_state();
        scene_populated(&mut s);
        assert!(visible_hook_banner(&s).is_none());
    }

    #[test]
    fn hook_banner_action_matches_mock_gap_and_message_alignment() {
        assert_eq!(HOOK_MESSAGE_X, 35.0);
        assert_eq!(HOOK_ACTION_X, 29.0);
        assert_eq!(HOOK_ACTION_CHIP_PAD, 6.0);
        assert_eq!(HOOK_ACTION_X + HOOK_ACTION_CHIP_PAD, HOOK_MESSAGE_X);
        assert_eq!(HOOK_ACTION_GAP, 8.0);
        assert_eq!(HOOK_PAD_TOP, 10.0);
        assert_eq!(HOOK_PAD_BOTTOM, 8.0);
        assert_eq!(HOOK_ICON_MT, 3.0);
    }

    #[test]
    fn blocked_banner_sits_under_the_titlebar_and_pushes_place_down() {
        let banner_h = 72.0;
        let (banner_y, place_y, h) = portrait_stack(TITLEBAR_H, banner_h);
        assert_eq!(h, banner_h);
        assert_eq!(banner_y, TITLEBAR_H);
        assert!(banner_y < place_y);
        assert_eq!(place_y, TITLEBAR_H + banner_h);
        let mut s = sample_state();
        scene_os_hook(&mut s);
        assert!(visible_hook_banner(&s).is_some());
        scene_screen_recording(&mut s);
        assert_eq!(
            visible_hook_banner(&s).map(|b| b.kind),
            Some(crate::hook_health::BannerKind::ScreenMissing)
        );
        let (_, label) = titlebar_status(&s);
        assert_eq!(label, "Watching Zed");
    }

    #[test]
    fn she15_portrait_copy_is_long_enough_to_need_wrap() {
        assert!(!FIRST_RUN_COPY.is_empty());
        assert!(!FIRST_RUN_COPY.to_ascii_lowercase().contains("principal"));
        assert!(IDLE_COPY.len() > 40);
        assert!(crate::capture::PERMISSION_HINT_MISSING.len() > 40);
        assert!(crate::capture::PERMISSION_HINT_MISMATCH.len() > 40);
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
            assert!(s.notice.is_none());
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
            // take_pending_ask hands the question to the decide turn (model request).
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
    fn coach_mode_persists_via_prefs_for_settings_replies() {
        // Design r3: reply modes only in Settings → Replies (no portrait chips).
        prefs::update(|p| p.coach_mode = CoachMode::ExplainAsWeGo);
        assert_eq!(prefs::current().coach_mode, CoachMode::ExplainAsWeGo);
        prefs::update(|p| p.coach_mode = CoachMode::JustTheAnswer);
        assert_eq!(prefs::current().coach_mode, CoachMode::JustTheAnswer);
        assert!(!CoachMode::ExplainAsWeGo.help().is_empty());
        assert!(!CoachMode::JustTheAnswer.help().is_empty());
    }

    #[test]
    fn place_save_on_edit_keeps_space_and_caret_while_typing() {
        // Regression: rewriting TextEdit::new(trim) on every keystroke ate the
        // trailing space in "foo bar" and reset the caret to the end of trim.
        let mut s = sample_state();
        let mut caret = 0usize;
        for ch in "foo bar".chars() {
            let mut buf = s.place_edit.text.clone();
            buf.insert(caret, ch);
            caret += ch.len_utf8();
            s.place_edit.text = buf;
            s.place_edit.anchor = caret;
            s.place_edit.focus = caret;
            s.commit_place_edit();
            assert_eq!(
                s.place_edit.focus, caret,
                "caret must survive save-on-edit after inserting {ch:?}"
            );
            assert_eq!(
                s.place_edit.text.chars().count(),
                caret,
                "buffer length must match typed prefix"
            );
        }
        assert_eq!(s.place_edit.text, "foo bar");
        assert!(
            s.place_edit.text.contains(' '),
            "space between foo and bar must remain while typing"
        );
        assert_eq!(s.place_edit.focus, "foo bar".len());
        assert!(s.place_user_set);
        assert!(s.place_prompted);
    }

    #[test]
    fn portrait_default_width_matches_mock_372() {
        assert!((PORTRAIT_SIZE.0 - 372.0).abs() < f32::EPSILON);
        assert!(PORTRAIT_MIN.0 >= 320.0);
        assert!((PORTRAIT_SIZE.1 - 640.0).abs() < f32::EPSILON);
    }

    #[test]
    fn newest_listening_words_stay_visible() {
        let long = "please sort this list by a custom comparison function now";
        let tail = interactions::newest_words(long);
        assert!(tail.ends_with("function now"));
        assert!(tail.chars().count() <= 20);
        assert_eq!(
            interactions::newest_words("Sort by a custom comparison"),
            "a custom comparison"
        );
        assert_eq!(interactions::newest_words("Listening…"), "Listening…");
    }

    #[test]
    fn hold_hint_hides_once_typing() {
        let state = InteractionState::default();
        let idle = interactions::composer_mode(
            crate::prefs::InputModality::VoiceAndTyping,
            &state,
            false,
        );
        assert!(matches!(
            idle,
            ComposerMode::Typing {
                show_hold_hint: true,
                ..
            }
        ));
        let typing = interactions::composer_mode(
            crate::prefs::InputModality::VoiceAndTyping,
            &state,
            true,
        );
        assert!(matches!(
            typing,
            ComposerMode::Typing {
                show_hold_hint: false,
                ..
            }
        ));
    }
}
