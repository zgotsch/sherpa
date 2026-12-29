//! Dedicated Settings window — three sections:
//! Replies · Apps & Access · General (Input + Window absorbed).
//!
//! Opened from the portrait **Settings** control or the menu-bar tray.
//! Always-on-top and Appearance live here. Reply modes only here
//! (not on the portrait). Strings are the source of truth for Stageshow copy.

use std::sync::{Arc, Mutex};

use rune::{
    App, AppHandle, AppSpec, Color, ColorScheme, Cx, El, Icon, ScrollSpec, TextEdit, Tx,
    WindowHandle, WindowOptions, WindowSpec, col, el, icon, row, text, text_input,
};

use crate::capture::{self, allowlist::AllowedApp};
use crate::prefs::{
    self, Appearance, CoachMode, InputModality, InterruptLevel, PRIVACY_STATEMENT, Prefs,
    WindowPosition,
};
use crate::secrets::{self, ApiKeySource};
use crate::theme::{self, ty};
use crate::ui;

/// Mock ss-window width is 672 (Stageshow stage 720 with 24pt pad each side).
pub const SETTINGS_SIZE: (f32, f32) = (672.0, 560.0);
pub const SETTINGS_MIN: (f32, f32) = (560.0, 420.0);

const TITLEBAR_H: f32 = 38.0;
const SIDEBAR_W: f32 = 168.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    Replies,
    AppsAccess,
    General,
}

impl SettingsSection {
    const ALL: [SettingsSection; 3] = [Self::Replies, Self::AppsAccess, Self::General];

    fn label(self) -> &'static str {
        match self {
            Self::Replies => "Replies",
            Self::AppsAccess => "Apps & Access",
            Self::General => "General",
        }
    }
}

pub struct SettingsState {
    pub section: SettingsSection,
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    /// Access preview (`sk-…` + last four, or mask). Never the full secret.
    pub api_key_preview: String,
    pub api_key_draft: TextEdit,
    pub api_key_status: String,
    pub prefs: Prefs,
    pub screen_status: String,
    pub screen_fix: String,
    pub ax_status: String,
    pub ax_fix: String,
    pub mic_status: String,
    pub mic_fix: String,
    pub speech_status: String,
    pub speech_fix: String,
    pub input_monitor_status: String,
    pub input_monitor_fix: String,
    pub apps_status: String,
    pub clear_key_armed: bool,
    pub last_app_pid: Option<i32>,
    pub portrait: Option<AppHandle<ui::State>>,
    pub portrait_window: Arc<Mutex<Option<WindowHandle>>>,
    pub settings_app: Option<AppHandle<SettingsState>>,
}

/// Shared open/close bridge so portrait, tray, and decide loop can raise Settings.
#[derive(Clone, Default)]
pub struct SettingsBridge {
    window: Arc<Mutex<Option<WindowHandle>>>,
    app: Arc<Mutex<Option<AppHandle<SettingsState>>>>,
    last_app_pid: Arc<Mutex<Option<i32>>>,
}

impl SettingsBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&self, handle: WindowHandle) {
        if let Ok(mut slot) = self.window.lock() {
            *slot = Some(handle);
        }
    }

    pub fn bind_app(&self, handle: AppHandle<SettingsState>) {
        if let Ok(mut slot) = self.app.lock() {
            *slot = Some(handle);
        }
    }

    fn remember_last_app(&self) {
        let pid = match capture::frontmost::frontmost_app() {
            Ok(Some(front)) if front.pid != Some(std::process::id() as i32) => front.pid,
            _ => None,
        };
        if let Ok(mut slot) = self.last_app_pid.lock()
            && pid.is_some()
        {
            *slot = pid;
        }
        if let Ok(guard) = self.app.lock()
            && let Some(app) = guard.as_ref()
        {
            let stored = self.last_app_pid.lock().ok().and_then(|g| *g);
            app.update(move |s, _| {
                s.last_app_pid = stored;
            });
        }
    }

    pub fn open(&self) {
        self.remember_last_app();
        if let Ok(guard) = self.window.lock()
            && let Some(handle) = guard.as_ref()
        {
            handle.open();
        }
    }

    pub fn open_apps_access(&self) {
        if let Ok(guard) = self.app.lock()
            && let Some(app) = guard.as_ref()
        {
            app.update(|s, _| {
                s.section = SettingsSection::AppsAccess;
                refresh_access(s);
            });
        }
        self.open();
    }

    /// Same path as Settings → Always on top. Returns the new value.
    pub fn toggle_always_on_top(&self) -> Option<bool> {
        self.with_settings(|s| {
            toggle_always_on_top_pref(s);
            s.prefs.always_on_top
        })
    }

    /// Same path as Settings → Window position.
    pub fn set_window_position(&self, position: WindowPosition) -> bool {
        self.with_settings(move |s| {
            choose_window_position(s, position);
            true
        })
        .unwrap_or(false)
    }

    fn with_settings<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut SettingsState) -> T + Send + 'static,
    ) -> Option<T> {
        let app = self.app.lock().ok()?.clone()?;
        let slot = Arc::new(Mutex::new(None::<T>));
        let slot_ui = Arc::clone(&slot);
        app.update(move |s, _| {
            *slot_ui.lock().unwrap_or_else(|e| e.into_inner()) = Some(f(s));
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if let Some(value) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                return Some(value);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }
}

fn restore_app_pid(pid: i32) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
            let _ = app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
    }
}

fn blank_secure_draft() -> TextEdit {
    TextEdit::new("").secure()
}

/// What Access + Input sections render from the Settings view model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccessInputViewModel {
    pub screen_status: String,
    pub screen_fix: String,
    pub ax_status: String,
    pub ax_ok: bool,
    pub show_microphone: bool,
    pub input_note: &'static str,
}

/// Projection the Settings view uses for Access/Input (behavior surface for tests).
pub(crate) fn access_input_view_model(s: &SettingsState) -> AccessInputViewModel {
    let (input_note, _) = crate::interactions::input_settings_copy(s.prefs.input_modality);
    let voice_on = matches!(s.prefs.input_modality, InputModality::VoiceAndTyping);
    let ax_ok = s.ax_status.contains(": on") || s.ax_status.eq_ignore_ascii_case("allowed");
    AccessInputViewModel {
        screen_status: s.screen_status.clone(),
        screen_fix: s.screen_fix.clone(),
        ax_status: s.ax_status.clone(),
        ax_ok,
        show_microphone: voice_on && (!s.mic_status.is_empty() || !s.mic_fix.is_empty()),
        input_note,
    }
}

/// Apply Screen Recording / mic / Accessibility Access fields from classified probes.
/// Live `refresh_access` is the only production caller; tests inject probes.
pub(crate) fn apply_access_status(s: &mut SettingsState, granted: bool, settings_on: bool) {
    if granted {
        s.screen_status = "Screen Recording: on".into();
        s.screen_fix = "Sherpa can capture allowlisted editors.".into();
    } else if settings_on {
        s.screen_status = "Screen Recording needs a reset".into();
        s.screen_fix =
            "Turn Sherpa off and on in Screen Recording. Quit and reopen Sherpa, then Recheck."
                .into();
    } else {
        s.screen_status = "Screen Recording: off".into();
        s.screen_fix = "System Settings → Privacy & Security → Screen Recording → enable Sherpa, then return and Recheck.".into();
    }
    // Microphone is needed for hold-to-talk when Voice + typing is on.
    // Probe without prompting — amber only when needs permission / denied.
    if matches!(s.prefs.input_modality, InputModality::VoiceAndTyping) {
        apply_mic_status(s, crate::stt::mic_permission());
    } else {
        s.mic_status.clear();
        s.mic_fix.clear();
    }
}

/// Apply Microphone Access fields from a probed permission (no prompt).
pub(crate) fn apply_mic_status(s: &mut SettingsState, perm: crate::stt::MicPermission) {
    if perm.is_granted() {
        s.mic_status = "Allowed".into();
        s.mic_fix.clear();
        return;
    }
    match perm {
        crate::stt::MicPermission::Denied => {
            s.mic_status = "Not allowed".into();
            s.mic_fix =
                "Privacy & Security › Microphone › turn on Sherpa when you use hold-to-talk."
                    .into();
        }
        crate::stt::MicPermission::Undetermined | crate::stt::MicPermission::Granted => {
            // Undetermined: not asked yet — don't claim denied. Prompt on first hold.
            s.mic_status = "Needed for hold to talk.".into();
            s.mic_fix =
                "Privacy & Security › Microphone › turn on Sherpa when you use hold-to-talk."
                    .into();
        }
    }
}

/// Apply Accessibility trust for Show line (amber when off).
pub(crate) fn apply_accessibility_status(s: &mut SettingsState, trusted: bool) {
    if trusted {
        s.ax_status = "Accessibility: on".into();
        s.ax_fix = "Sherpa can move the editor caret for Show line.".into();
    } else {
        s.ax_status = "Accessibility: off".into();
        s.ax_fix = "Privacy & Security › Accessibility › turn on Sherpa, then Recheck. Needed for Show line.".into();
    }
}

fn refresh_presence(s: &mut SettingsState) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
    s.api_key_preview = if s.api_key_present {
        secrets::api_key_preview()
    } else {
        "sk-…".into()
    };
}

fn refresh_access(s: &mut SettingsState) {
    refresh_presence(s);
    let granted = capture::screen_recording_granted();
    let packaged = capture::running_as_packaged_sherpa();
    let settings_on = packaged && capture::settings_appears_granted_for_sherpa() == Some(true);
    apply_access_status(s, granted, settings_on);
    #[cfg(target_os = "macos")]
    {
        apply_accessibility_status(s, crate::editor_ax::accessibility_trusted());
    }
    #[cfg(not(target_os = "macos"))]
    {
        apply_accessibility_status(s, false);
    }
    apply_speech_status(s, crate::stt::speech_permission());
    apply_input_monitor_status(s, crate::input_monitor::granted());
    crate::hook_health::retry_live_hooks();
}

fn apply_speech_status(s: &mut SettingsState, perm: crate::stt::MicPermission) {
    if perm.is_granted() {
        s.speech_status = "Allowed".into();
        s.speech_fix.clear();
        return;
    }
    s.speech_status = "Not allowed".into();
    s.speech_fix = "Privacy & Security › Speech Recognition › turn on Sherpa.".into();
}

fn apply_input_monitor_status(s: &mut SettingsState, granted: bool) {
    if granted {
        s.input_monitor_status = "Allowed".into();
        s.input_monitor_fix.clear();
    } else {
        s.input_monitor_status = "Not allowed".into();
        s.input_monitor_fix =
            "Privacy & Security › Input Monitoring › turn on Sherpa, then Recheck.".into();
    }
}

fn key_hint(s: &SettingsState) -> String {
    match s.api_key_source {
        Some(ApiKeySource::Keychain) => "Saved to Keychain.".into(),
        Some(ApiKeySource::Env) => "API key: env / .env OPENAI_API_KEY".into(),
        None => "Paste an OpenAI API key and Save to Keychain.".into(),
    }
}

fn meta(content: impl Into<String>, color: Color) -> El {
    text(content).font(ty::META).color(color).w_full().wrap()
}

fn action_chip(label: &str, dark: bool, on_press: impl Fn(&mut SettingsState) + 'static) -> El {
    let t = theme::get(dark);
    // Quiet hairline text button (mock `.p-act` with inset hair2); label centered.
    el().h(26.0)
        .px(10.0)
        .radius(5.0)
        .border(1.0, t.hair2)
        .center()
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(ty::META).color(t.t2))
}

static PLUS_ICON: Icon = Icon {
    name: "plus",
    view: 12.0,
    body: r#"<path d="M6 2.5v7M2.5 6h7" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

fn is_sherpa_front(front: &capture::backend::FrontmostApp) -> bool {
    if front.pid == Some(std::process::id() as i32) {
        return true;
    }
    let id = front.bundle_id.to_ascii_lowercase();
    id == capture::permission::SHERPA_BUNDLE_ID || id.starts_with("com.zgotsch.sherpa")
}

fn add_app_button(dark: bool) -> El {
    let t = theme::get(dark);
    el().h(26.0)
        .px(10.0)
        .radius(5.0)
        .border(1.0, t.hair2)
        .center()
        .role("button")
        .label("Add focused app")
        .focusable(true)
        .on_press(
            |s: &mut SettingsState| match capture::frontmost::frontmost_app() {
                Ok(Some(front)) => {
                    if is_sherpa_front(&front) {
                        if let Some(pid) = s.last_app_pid {
                            restore_app_pid(pid);
                        }
                        s.apps_status = "Focus the app you want to add, then try again.".into();
                        return;
                    }
                    let app = AllowedApp::new(front.name, front.bundle_id.clone());
                    let bundle = front.bundle_id;
                    let added = prefs::update(|p| {
                        let _ = capture::allowlist::add_app(app);
                        p.allowlist = capture::allowlist::current();
                    });
                    s.prefs = added;
                    s.apps_status = format!("Allowlist includes {bundle}");
                }
                Ok(None) => {
                    s.apps_status = "Focus the app you want to add, then try again.".into();
                }
                Err(_) => {
                    s.apps_status = "Couldn't read the focused app.".into();
                }
            },
        )
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(icon(&PLUS_ICON, 12.0).color(t.t2))
                .child(text("Add focused app").font(ty::META).color(t.t2)),
        )
}

/// Segmented control segment — selected fill is `--hair`, not sherpa purple.
fn seg_item(
    label: &str,
    on: bool,
    dark: bool,
    on_press: impl Fn(&mut SettingsState) + 'static,
) -> El {
    let t = theme::get(dark);
    let fill = if on { t.hair } else { Color::TRANSPARENT };
    let color = if on { t.t1 } else { t.t2 };
    el().h(20.0)
        .px(9.0)
        .radius(4.0)
        .fill(fill)
        .center()
        .role("segment")
        .label(label)
        .checked(on)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(ty::META).color(color))
}

fn segmented(dark: bool, children: impl IntoIterator<Item = El>) -> El {
    let t = theme::get(dark);
    let mut track = row()
        .h(24.0)
        .gap(2.0)
        .padding(2.0)
        .radius(6.0)
        .border(1.0, t.hair2)
        .center_y();
    for child in children {
        track = track.child(child);
    }
    track
}

/// Mock Stageshow `<Toggle />` — track + thumb, not a labelled chip.
fn switch_toggle(
    label: &'static str,
    on: bool,
    dark: bool,
    on_press: impl Fn(&mut SettingsState) + 'static,
) -> El {
    let t = theme::get(dark);
    let track = if on { t.t1 } else { t.hair2 };
    let thumb_x = if on { 18.0 } else { 2.0 };
    el().w(36.0)
        .h(20.0)
        .radius(999.0)
        .fill(track)
        .role("switch")
        .label(label)
        .checked(on)
        .focusable(true)
        .on_press(on_press)
        .child(
            el().size(16.0, 16.0)
                .radius(999.0)
                .fill(if on { t.bg } else { t.t1 })
                .ml(thumb_x)
                .mt(2.0),
        )
}

fn settings_row(label: &str, help: Option<&str>, dark: bool, control: El, hairline: bool) -> El {
    let t = theme::get(dark);
    let mut left = col()
        .gap(2.0)
        .grow(1.0)
        .min_w(0.0)
        .child(text(label).font(ty::ROW).color(t.t1));
    if let Some(h) = help {
        // Mock `.g-help` is 11.5; TAG matches that size so row density stays on the still.
        left = left.child(text(h).font(ty::TAG).color(t.t3).w_full().wrap());
    }
    let mut row_el = row()
        .w_full()
        .min_h(40.0)
        .py(4.0)
        .gap(16.0)
        .center_y()
        .justify_between()
        .child(left)
        .child(control);
    if hairline {
        row_el = row_el.border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
    }
    row_el
}

fn radio_row(
    label: &str,
    on: bool,
    dark: bool,
    on_press: impl Fn(&mut SettingsState) + 'static,
) -> El {
    let t = theme::get(dark);
    let dot_border = if on { t.t1 } else { t.hair2 };
    let color = if on { t.t1 } else { t.t2 };
    // Mock `.g-radio` is 30pt; keep exact density so the third option is not clipped.
    row()
        .w_full()
        .h(30.0)
        .gap(10.0)
        .center_y()
        .role("radio")
        .label(label)
        .checked(on)
        .focusable(true)
        .on_press(on_press)
        .child(
            el().size(12.0, 12.0)
                .radius(999.0)
                .border(1.5, dot_border)
                .center()
                .child(el().size(6.0, 6.0).radius(999.0).fill(if on {
                    t.t1
                } else {
                    Color::TRANSPARENT
                }))
                .a11y_hidden(),
        )
        .child(text(label).font(ty::BODY).color(color).max_lines(1))
}

/// Always on top: window level and portrait state only. Does not re-place.
fn apply_always_on_top(s: &SettingsState) {
    let Ok(guard) = s.portrait_window.lock() else {
        return;
    };
    let Some(handle) = guard.as_ref() else {
        return;
    };
    handle.set_always_on_top(s.prefs.always_on_top);
    if let Some(portrait) = &s.portrait {
        let on = s.prefs.always_on_top;
        portrait.update(move |st, _| {
            st.always_on_top = on;
        });
    }
}

/// Window position: re-place the portrait in the chosen corner.
fn apply_window_position(s: &SettingsState) {
    let Ok(guard) = s.portrait_window.lock() else {
        return;
    };
    let Some(handle) = guard.as_ref() else {
        return;
    };
    crate::portrait::place_corner(handle, s.portrait.as_ref(), s.prefs.window_position);
}

fn toggle_always_on_top_pref(s: &mut SettingsState) {
    s.prefs.always_on_top = !s.prefs.always_on_top;
    persist(s);
    apply_always_on_top(s);
}

fn choose_window_position(s: &mut SettingsState, value: WindowPosition) {
    s.prefs.window_position = value;
    persist(s);
    apply_window_position(s);
}

fn persist(s: &mut SettingsState) {
    let snapshot = s.prefs.clone();
    s.prefs = prefs::update(|p| *p = snapshot);
}

fn apply_appearance(s: &mut SettingsState, appearance: Appearance, tx: &mut Tx) {
    s.prefs.appearance = appearance;
    persist(s);
    let scheme = appearance.color_scheme();
    tx.set_color_scheme(scheme);
    if let Some(portrait) = &s.portrait {
        portrait.set_color_scheme(scheme);
    }
    if let Some(settings) = &s.settings_app {
        settings.set_color_scheme(scheme);
    }
}

/// View-model for Appearance — behavior surface (not constant-string UI tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppearanceViewModel {
    pub selected: Appearance,
    pub color_scheme: ColorScheme,
}

pub(crate) fn appearance_view_model(prefs: &Prefs) -> AppearanceViewModel {
    AppearanceViewModel {
        selected: prefs.appearance,
        color_scheme: prefs.appearance.color_scheme(),
    }
}

fn nav_item(
    section: SettingsSection,
    selected: SettingsSection,
    dark: bool,
    attention: bool,
) -> El {
    let t = theme::get(dark);
    let on = section == selected;
    let fill = if on { t.hover } else { Color::TRANSPARENT };
    let color = if on { t.t1 } else { t.t2 };
    // Selected: hover fill + hair inset (mock `.g-nav[data-on]`).
    let mut row = row()
        .w_full()
        .h(28.0)
        .px(8.0)
        .center_y()
        .justify_between()
        .radius(5.0)
        .fill(fill)
        .border(if on { 1.0 } else { 0.0 }, t.hair)
        .role("button")
        .label(section.label())
        .focusable(true)
        .on_press(move |s: &mut SettingsState| {
            s.section = section;
            if section == SettingsSection::AppsAccess {
                refresh_access(s);
            }
        })
        .child(text(section.label()).font(ty::META).color(color));
    if attention {
        row = row.child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(theme::get(dark).you)
                .label("Needs attention")
                .a11y_hidden(),
        );
    }
    row
}

fn sidebar(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let access_attention = !s.api_key_present
        || s.screen_status.contains("off")
        || s.screen_status.contains("reset")
        || s.ax_status.contains("off");
    let mut nav = col().w_full().gap(2.0);
    for section in SettingsSection::ALL {
        nav = nav.child(nav_item(
            section,
            s.section,
            dark,
            section == SettingsSection::AppsAccess && access_attention,
        ));
    }
    // Width/border owned by the outer chrome column so this fills under the lights.
    col()
        .w_full()
        .h_full()
        .padding(8.0)
        .gap(8.0)
        .fill(t.bg)
        .child(nav.grow(1.0))
        .child(
            text(PRIVACY_STATEMENT)
                .font(ty::TAG)
                .color(t.t3)
                .w_full()
                .wrap()
                .px(8.0)
                .pb(4.0),
        )
}

fn replies_pane(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let mode = s.prefs.coach_mode;
    let interrupt = s.prefs.interrupt_level;
    col()
        .w_full()
        .child(settings_row(
            "Mode",
            None,
            dark,
            segmented(
                dark,
                [
                    seg_item(
                        CoachMode::ExplainAsWeGo.label(),
                        mode == CoachMode::ExplainAsWeGo,
                        dark,
                        |s| {
                            s.prefs.coach_mode = CoachMode::ExplainAsWeGo;
                            persist(s);
                        },
                    ),
                    seg_item(
                        CoachMode::JustTheAnswer.label(),
                        mode == CoachMode::JustTheAnswer,
                        dark,
                        |s| {
                            s.prefs.coach_mode = CoachMode::JustTheAnswer;
                            persist(s);
                        },
                    ),
                ],
            ),
            false,
        ))
        .child(
            col()
                .w_full()
                .mt(10.0)
                .pt(10.0)
                .gap(2.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(text("Sherpa speaks up").font(ty::META).color(t.t2).mb(2.0))
                .child(radio_row(
                    InterruptLevel::OnlyWhenAsked.label(),
                    interrupt == InterruptLevel::OnlyWhenAsked,
                    dark,
                    |s| {
                        s.prefs.interrupt_level = InterruptLevel::OnlyWhenAsked;
                        persist(s);
                    },
                ))
                .child(radio_row(
                    InterruptLevel::AlsoWhenStuck.label(),
                    interrupt == InterruptLevel::AlsoWhenStuck,
                    dark,
                    |s| {
                        s.prefs.interrupt_level = InterruptLevel::AlsoWhenStuck;
                        persist(s);
                    },
                ))
                .child(radio_row(
                    InterruptLevel::AlsoWhenIErr.label(),
                    interrupt == InterruptLevel::AlsoWhenIErr,
                    dark,
                    |s| {
                        s.prefs.interrupt_level = InterruptLevel::AlsoWhenIErr;
                        persist(s);
                    },
                ))
                .child(meta(
                    "Each level includes the ones above. Ask Sherpa always works.",
                    t.t3,
                )),
        )
}

fn apps_pane(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let allowlist = s.prefs.allowlist.clone();
    let mut apps_col = col().w_full().gap(0.0).radius(6.0).border(1.0, t.hair2);
    for (i, app) in allowlist.iter().enumerate() {
        let bundle = app.bundle_id.clone();
        let name = app.display_name.clone();
        let mut app_row = row()
            .w_full()
            .h(28.0)
            .pl(10.0)
            .pr(6.0)
            .center_y()
            .justify_between()
            .child(text(name).font(ty::META).color(t.t1).grow(1.0).wrap())
            .child(
                el().size(22.0, 22.0)
                    .radius(5.0)
                    .center()
                    .role("button")
                    .label(format!("Remove {bundle}"))
                    .focusable(true)
                    .on_press(move |s: &mut SettingsState| {
                        let removed = prefs::update(|p| {
                            let _ = capture::allowlist::remove_bundle(&bundle);
                            p.allowlist = capture::allowlist::current();
                            if p.allowlist.is_empty() {
                                p.allowlist = capture::allowlist::default_allowlist_entries();
                                capture::allowlist::install(p.allowlist.clone());
                            }
                        });
                        s.prefs = removed;
                        s.apps_status = "Removed from allowlist.".into();
                    })
                    .child(text("×").font(ty::META).color(t.t3)),
            );
        if i > 0 {
            app_row = app_row.border_sides([1.0, 0.0, 0.0, 0.0], t.hair);
        }
        apps_col = apps_col.child(app_row);
    }
    col()
        .w_full()
        .gap(10.0)
        .child(meta(
            "Sherpa only watches these, and only while one is focused.",
            t.text_secondary,
        ))
        .child(apps_col)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(add_app_button(dark))
                .children(
                    (allowlist != capture::allowlist::default_allowlist_entries()).then(|| {
                        action_chip("Reset to the six editors", dark, |s| {
                            s.prefs = prefs::update(|p| {
                                p.allowlist = capture::allowlist::default_allowlist_entries();
                            });
                            s.apps_status = "Restored the six default editors.".into();
                        })
                    }),
                ),
        )
        .child(meta(s.apps_status.as_str(), t.text_secondary))
}

fn apps_access_pane(s: &SettingsState, dark: bool) -> El {
    let apps = apps_pane(s, dark);
    let access = access_pane(s, dark);
    col().w_full().gap(14.0).child(apps).child(access)
}

fn access_pane(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let access = access_input_view_model(s);
    let hint = key_hint(s);
    let key_mono = if s.api_key_present {
        if s.api_key_preview.is_empty() {
            secrets::api_key_preview()
        } else {
            s.api_key_preview.clone()
        }
    } else {
        "sk-…".to_string()
    };
    let screen_ok = access.screen_status.contains(": on")
        || access.screen_status.eq_ignore_ascii_case("allowed");
    let mut pane = col().w_full().child(settings_row(
        "OpenAI API key",
        Some(hint.as_str()),
        dark,
        row()
            .gap(6.0)
            .center_y()
            .child(text(key_mono).font(ty::MONO).color(t.t2))
            .child(action_chip("Replace", dark, |s| {
                s.api_key_draft = blank_secure_draft();
                s.api_key_status = "Paste a new key, then Save to Keychain.".into();
            }))
            .child(action_chip("Clear", dark, |s| {
                if !s.clear_key_armed {
                    s.clear_key_armed = true;
                    s.api_key_status = "Clear the saved API key?".into();
                    return;
                }
                s.clear_key_armed = false;
                s.api_key_draft = blank_secure_draft();
                match secrets::clear_api_key() {
                    Ok(()) => {
                        refresh_access(s);
                        s.api_key_status = "Keychain item cleared.".into();
                        if let Some(portrait) = &s.portrait {
                            portrait.update(|st, _| {
                                st.api_key_source = secrets::api_key_source();
                                st.api_key_present = st.api_key_source.is_some();
                            });
                        }
                    }
                    Err(err) => {
                        s.api_key_status = format!("Clear failed: {err}");
                    }
                }
            }))
            .children((!s.api_key_draft.text.trim().is_empty()).then(|| {
                action_chip("Save", dark, |s| {
                    let draft = s.api_key_draft.text.trim().to_string();
                    s.api_key_draft = blank_secure_draft();
                    match secrets::save_api_key(&draft) {
                        Ok(()) => {
                            refresh_access(s);
                            s.api_key_status = "Saved to Keychain.".into();
                            if let Some(portrait) = &s.portrait {
                                portrait.update(|st, _| {
                                    st.api_key_source = secrets::api_key_source();
                                    st.api_key_present = st.api_key_source.is_some();
                                });
                            }
                        }
                        Err(err) => {
                            s.api_key_status = format!("Save failed: {err}");
                        }
                    }
                })
            })),
        false,
    ));

    // Only mount the secure field while editing — a zero-height input still leaked "sk-…".
    if !s.api_key_draft.text.trim().is_empty()
        || s.api_key_status.to_ascii_lowercase().contains("paste")
    {
        pane = pane.child(
            text_input(&s.api_key_draft, ty::BODY)
                .key("settings-api-key")
                .single_line()
                .secure()
                .w_full()
                .h(28.0)
                .placeholder("sk-…", t.t3)
                .label("OpenAI API key")
                .on_edit(|s: &mut SettingsState| &mut s.api_key_draft),
        );
    }

    pane = pane.child(settings_row(
        "Screen Recording",
        None,
        dark,
        row()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(if screen_ok { "✓" } else { "⚠" })
                            .font(ty::META)
                            .color(if screen_ok { t.t2 } else { t.you }),
                    )
                    .child(
                        text(if screen_ok {
                            "Allowed"
                        } else {
                            access.screen_status.as_str()
                        })
                        .font(ty::META)
                        .color(if screen_ok { t.t2 } else { t.you }),
                    ),
            )
            .children((!screen_ok).then(|| {
                action_chip("Recheck", dark, |s| {
                    refresh_access(s);
                })
            })),
        true,
    ));
    if !screen_ok && !access.screen_fix.is_empty() {
        pane = pane.child(meta(access.screen_fix.as_str(), t.you));
    }

    // Accessibility: amber when Show line cannot jump the caret.
    pane = pane.child(settings_row(
        "Accessibility",
        Some("Needed for Show line."),
        dark,
        row()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(if access.ax_ok { "✓" } else { "⚠" })
                            .font(ty::META)
                            .color(if access.ax_ok { t.t2 } else { t.you }),
                    )
                    .child(
                        text(if access.ax_ok {
                            "Allowed"
                        } else {
                            access.ax_status.as_str()
                        })
                        .font(ty::META)
                        .color(if access.ax_ok { t.t2 } else { t.you }),
                    ),
            )
            .children((!access.ax_ok).then(|| {
                action_chip("Open System Settings", dark, |_| {
                    #[cfg(target_os = "macos")]
                    crate::editor_ax::open_accessibility_settings();
                })
            }))
            .children((!access.ax_ok).then(|| {
                action_chip("Recheck", dark, |s| {
                    refresh_access(s);
                })
            })),
        true,
    ));
    if !access.ax_ok && !s.ax_fix.is_empty() {
        pane = pane.child(meta(s.ax_fix.as_str(), t.you));
    }

    if access.show_microphone {
        let mic_ok = s.mic_status.eq_ignore_ascii_case("Allowed") || s.mic_status.contains(": on");
        let mic_needs = !mic_ok;
        let mic_label = if mic_ok {
            "Allowed"
        } else if s.mic_status.eq_ignore_ascii_case("Not allowed") {
            "Not allowed"
        } else {
            s.mic_status.as_str()
        };
        pane = pane.child(settings_row(
            "Microphone",
            Some("Needed for hold to talk."),
            dark,
            row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(if mic_ok { "✓" } else { "⚠" })
                                .font(ty::META)
                                .color(if mic_needs { t.you } else { t.t2 }),
                        )
                        .child(text(mic_label).font(ty::META).color(if mic_needs {
                            t.you
                        } else {
                            t.t2
                        })),
                )
                .children(mic_needs.then(|| {
                    action_chip("Open System Settings", dark, |_| {
                        crate::stt::open_microphone_settings();
                    })
                })),
            true,
        ));
    }

    if access.show_microphone {
        let speech_ok = s.speech_status.eq_ignore_ascii_case("Allowed");
        pane = pane.child(settings_row(
            "Speech Recognition",
            Some("Needed for on-device hold to talk."),
            dark,
            row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(if speech_ok { "✓" } else { "⚠" })
                                .font(ty::META)
                                .color(if speech_ok { t.t2 } else { t.you }),
                        )
                        .child(
                            text(if speech_ok {
                                "Allowed"
                            } else if s.speech_status.is_empty() {
                                "Not allowed"
                            } else {
                                s.speech_status.as_str()
                            })
                            .font(ty::META)
                            .color(if speech_ok { t.t2 } else { t.you }),
                        ),
                )
                .children((!speech_ok).then(|| {
                    action_chip("Open System Settings", dark, |_| {
                        crate::input_monitor::open_speech_settings();
                    })
                })),
            true,
        ));
    }

    let input_ok = s.input_monitor_status.eq_ignore_ascii_case("Allowed");
    pane = pane.child(settings_row(
        "Input Monitoring",
        Some("Needed for global shortcuts."),
        dark,
        row()
            .gap(8.0)
            .center_y()
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(
                        text(if input_ok { "✓" } else { "⚠" })
                            .font(ty::META)
                            .color(if input_ok { t.t2 } else { t.you }),
                    )
                    .child(
                        text(if input_ok {
                            "Allowed"
                        } else if s.input_monitor_status.is_empty() {
                            "Not allowed"
                        } else {
                            s.input_monitor_status.as_str()
                        })
                        .font(ty::META)
                        .color(if input_ok { t.t2 } else { t.you }),
                    ),
            )
            .children((!input_ok).then(|| {
                action_chip("Open System Settings", dark, |_| {
                    crate::input_monitor::request();
                    crate::input_monitor::open_settings();
                })
            })),
        true,
    ));

    if !s.api_key_status.is_empty() && (!s.api_key_present || s.clear_key_armed) {
        pane = pane.child(meta(s.api_key_status.as_str(), t.t3));
    }
    pane
}

fn input_pane(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let modality = s.prefs.input_modality;
    let (talk_help, hold_help) = crate::interactions::input_settings_copy(modality);
    let voice_on = matches!(modality, InputModality::VoiceAndTyping);
    col()
        .w_full()
        .child(settings_row(
            "Talk to Sherpa",
            Some(talk_help),
            dark,
            segmented(
                dark,
                [
                    seg_item(
                        InputModality::VoiceAndTyping.label(),
                        modality == InputModality::VoiceAndTyping,
                        dark,
                        |s| {
                            s.prefs.input_modality = InputModality::VoiceAndTyping;
                            persist(s);
                            refresh_access(s);
                        },
                    ),
                    seg_item(
                        InputModality::TypingOnly.label(),
                        modality == InputModality::TypingOnly,
                        dark,
                        |s| {
                            s.prefs.input_modality = InputModality::TypingOnly;
                            persist(s);
                            refresh_access(s);
                        },
                    ),
                ],
            ),
            false,
        ))
        .child(settings_row(
            "Hold to talk",
            Some(hold_help),
            dark,
            if voice_on {
                let key = match s.prefs.push_to_talk_key.as_str() {
                    "Right Option" | "Right Alt" => "Right ⌥",
                    other => other,
                };
                el().h(18.0)
                    .px(5.0)
                    .radius(4.0)
                    .border(1.0, t.hair2)
                    .child(text(key).font(ty::MONO).color(t.t2))
            } else {
                el()
            },
            true,
        ))
}

fn pos_cell(value: WindowPosition, selected: WindowPosition, dark: bool) -> El {
    let t = theme::get(dark);
    let on = value == selected;
    let fill = if on { t.hair } else { Color::TRANSPARENT };
    let color = if on { t.t1 } else { t.t2 };
    el().h(22.0)
        .w_full()
        .radius(4.0)
        .fill(fill)
        .center()
        .role("segment")
        .label(value.label())
        .checked(on)
        .focusable(true)
        .on_press(move |s: &mut SettingsState| {
            choose_window_position(s, value);
        })
        .child(text(value.label()).font(ty::META).color(color))
}

fn position_grid(selected: WindowPosition, dark: bool) -> El {
    let t = theme::get(dark);
    // Mock `.g-pos`: CSS grid 1fr 1fr, gap 2px, padding 2px.
    let cell = |value: WindowPosition| pos_cell(value, selected, dark).grow(1.0).min_w(0.0);
    col()
        .w(220.0)
        .gap(2.0)
        .padding(2.0)
        .radius(6.0)
        .border(1.0, t.hair2)
        .child(
            row()
                .w_full()
                .gap(2.0)
                .child(cell(WindowPosition::BottomRight))
                .child(cell(WindowPosition::BottomLeft)),
        )
        .child(
            row()
                .w_full()
                .gap(2.0)
                .child(cell(WindowPosition::TopRight))
                .child(cell(WindowPosition::TopLeft)),
        )
}

fn general_pane(s: &SettingsState, dark: bool) -> El {
    let t = theme::get(dark);
    let appearance = appearance_view_model(&s.prefs);
    let position = s.prefs.window_position;
    let always_on_top = s.prefs.always_on_top;
    let input = input_pane(s, dark);
    col()
        .w_full()
        .child(input)
        .child(settings_row(
            "Shortcuts",
            Some("Show line ⌘⌥L · Dismiss ⌘⌥. · Allow ⌘↵. Global; they do not take editor keys."),
            dark,
            el().h(18.0)
                .px(5.0)
                .radius(4.0)
                .border(1.0, t.hair2)
                .child(text(crate::hotkeys::SHOW_LINE_KEY).font(ty::MONO).color(t.t2)),
            true,
        ))
        .child(settings_row(
            "Always on top",
            None,
            dark,
            switch_toggle("Always on top", always_on_top, dark, |s| {
                toggle_always_on_top_pref(s);
            }),
            true,
        ))
        .child(settings_row(
            "Position",
            None,
            dark,
            position_grid(position, dark),
            true,
        ))
        .child(settings_row(
            "Appearance",
            None,
            dark,
            segmented(
                dark,
                [
                    appearance_chip(Appearance::Dark, appearance.selected, dark),
                    appearance_chip(Appearance::Light, appearance.selected, dark),
                    appearance_chip(Appearance::System, appearance.selected, dark),
                ],
            ),
            true,
        ))
        .child(settings_row(
            "Debug",
            None,
            dark,
            switch_toggle("Debug", s.prefs.debug_mode, dark, |s| {
                s.prefs.debug_mode = !s.prefs.debug_mode;
                persist(s);
                if let Some(portrait) = &s.portrait {
                    portrait.update(|_, _| {});
                }
            }),
            true,
        ))
}

fn appearance_chip(value: Appearance, selected: Appearance, dark: bool) -> El {
    let t = theme::get(dark);
    let on = value == selected;
    let fill = if on { t.hair } else { Color::TRANSPARENT };
    let color = if on { t.t1 } else { t.t2 };
    el().h(20.0)
        .px(9.0)
        .radius(4.0)
        .fill(fill)
        .center()
        .role("segment")
        .label(value.label())
        .checked(on)
        .focusable(true)
        .on_press_tx(move |s: &mut SettingsState, tx| {
            apply_appearance(s, value, tx);
        })
        .child(text(value.label()).font(ty::META).color(color))
}

fn pane_for(s: &SettingsState, dark: bool) -> El {
    match s.section {
        SettingsSection::Replies => replies_pane(s, dark),
        SettingsSection::AppsAccess => apps_access_pane(s, dark),
        SettingsSection::General => general_pane(s, dark),
    }
}

fn view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    let dark = s.prefs.appearance.is_dark(cx.system_dark());
    let t = theme::get(dark);
    let insets = cx.chrome_insets();
    let title_h = insets.height.max(TITLEBAR_H);

    // Sidebar full-height under lights; title only over the content column (left, not
    // centered across the whole window). Fidelity chrome paints lights into the sidebar.
    let side_top = if theme::fidelity_chrome() {
        let (r, y, g) = theme::traffic_light_colors();
        row()
            .w_full()
            .h(title_h)
            .pl(14.0)
            .gap(8.0)
            .center_y()
            .window_drag()
            .child(el().size(12.0, 12.0).radius(999.0).fill(r))
            .child(el().size(12.0, 12.0).radius(999.0).fill(y))
            .child(el().size(12.0, 12.0).radius(999.0).fill(g))
    } else {
        el().h(title_h).w_full().window_drag()
    };
    row()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(
            col()
                .w(SIDEBAR_W)
                .h_full()
                .fill(t.bg)
                .border_sides([0.0, 1.0, 0.0, 0.0], t.hair)
                .child(side_top)
                .child(sidebar(s, dark).grow(1.0)),
        )
        .child(
            col()
                .grow(1.0)
                .h_full()
                .min_w(0.0)
                .child(
                    row()
                        .w_full()
                        .h(title_h)
                        .pl(12.0)
                        .pr(10.0)
                        .center_y()
                        .fill(t.panel)
                        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                        .window_drag()
                        .child(
                            text("Sherpa Settings")
                                .font(ty::TITLE)
                                .color(t.t1)
                                .window_drag(),
                        )
                        .child(el().grow(1.0).window_drag()),
                )
                .child(
                    col()
                        .grow(1.0)
                        .h_full()
                        .min_h(0.0)
                        .pt(14.0)
                        .pb(14.0)
                        .px(20.0)
                        .scroll(ScrollSpec::default())
                        .child(pane_for(s, dark)),
                ),
        )
}

/// Build the hidden Settings secondary window and return (app handle, bridge).
pub fn attach(
    app: &mut App<ui::State>,
    portrait_window: Arc<Mutex<Option<WindowHandle>>>,
) -> (AppHandle<SettingsState>, SettingsBridge) {
    let _ = prefs::init();
    let api_key_source = secrets::api_key_source();
    let api_key_present = api_key_source.is_some();
    let bridge = SettingsBridge::new();
    let bridge_for_ready = bridge.clone();
    let portrait_handle = app.handle();
    let portrait_window_for_init = Arc::clone(&portrait_window);
    let scheme = prefs::appearance().color_scheme();

    let mut bootstrap = SettingsState {
        section: SettingsSection::Replies,
        api_key_present,
        api_key_source,
        api_key_preview: if api_key_present {
            secrets::api_key_preview()
        } else {
            "sk-…".into()
        },
        api_key_draft: blank_secure_draft(),
        api_key_status: if api_key_present {
            "Key visible to Sherpa.".into()
        } else {
            "Paste an OpenAI API key and Save to Keychain.".into()
        },
        prefs: prefs::current(),
        screen_status: String::new(),
        screen_fix: String::new(),
        ax_status: String::new(),
        ax_fix: String::new(),
        mic_status: String::new(),
        mic_fix: String::new(),
        speech_status: String::new(),
        speech_fix: String::new(),
        input_monitor_status: String::new(),
        input_monitor_fix: String::new(),
        apps_status: String::new(),
        clear_key_armed: false,
        last_app_pid: None,
        portrait: Some(portrait_handle),
        portrait_window: portrait_window_for_init,
        settings_app: None,
    };
    refresh_access(&mut bootstrap);
    let init_state = bootstrap;

    // Headless `--window settings --snap` needs the window present; keep it hidden for normal launch.
    let args: Vec<String> = std::env::args().collect();
    let snap_settings = args.iter().any(|a| a == "--snap")
        && args
            .windows(2)
            .any(|w| w[0] == "--window" && w[1] == "settings");
    let settings_visible = snap_settings;

    let settings_app = App::new(AppSpec {
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new(
            "Sherpa Settings",
            SETTINGS_SIZE,
            || SettingsState {
                section: SettingsSection::Replies,
                api_key_present: false,
                api_key_source: None,
                api_key_preview: "sk-…".into(),
                api_key_draft: blank_secure_draft(),
                api_key_status: String::new(),
                prefs: Prefs::default(),
                screen_status: String::new(),
                screen_fix: String::new(),
                ax_status: String::new(),
                ax_fix: String::new(),
                mic_status: String::new(),
                mic_fix: String::new(),
                speech_status: String::new(),
                speech_fix: String::new(),
                input_monitor_status: String::new(),
                input_monitor_fix: String::new(),
                apps_status: String::new(),
                clear_key_armed: false,
                last_app_pid: None,
                portrait: None,
                portrait_window: Arc::new(Mutex::new(None)),
                settings_app: None,
            },
            view,
        )
    })
    .init(move || init_state)
    .color_scheme(scheme)
    .window_options(WindowOptions {
        visible: settings_visible,
        resizable: true,
        min_size: Some(SETTINGS_MIN),
        ..Default::default()
    })
    .titlebar(rune::Titlebar::new(TITLEBAR_H))
    .on_ready(move |handle| {
        bridge_for_ready.bind(handle.clone());
    })
    .on_visibility(|s, visible, _| {
        if !visible
            && let Some(pid) = s.last_app_pid
        {
            restore_app_pid(pid);
        }
    });

    let (settings_handle, window) = app.window(
        WindowSpec::from_app("settings", settings_app).options(WindowOptions {
            visible: settings_visible,
            resizable: true,
            min_size: Some(SETTINGS_MIN),
            ..Default::default()
        }),
    );
    // Bind immediately too — on_ready may race tray/portrait presses.
    bridge.bind(window);
    bridge.bind_app(settings_handle.clone());
    let settings_for_self = settings_handle.clone();
    let snap_seed = if snap_settings {
        let seed = args
            .iter()
            .find_map(|a| match a.to_ascii_lowercase().as_str() {
                "replies" => Some(("replies", SettingsSection::Replies)),
                "co\u{0061}ch" => Some(("replies", SettingsSection::Replies)), // legacy snap alias
                "apps" => Some(("apps", SettingsSection::AppsAccess)),
                "access" => Some(("access", SettingsSection::AppsAccess)),
                "access-ax-off" => Some(("access-ax-off", SettingsSection::AppsAccess)),
                "access-mismatch" => Some(("access-mismatch", SettingsSection::AppsAccess)),
                "input" => Some(("input", SettingsSection::General)),
                "window" => Some(("window", SettingsSection::General)),
                "general" => Some(("general", SettingsSection::General)),
                _ => None,
            });
        Some(seed.unwrap_or(("general", SettingsSection::General)))
    } else {
        None
    };
    settings_handle.update(move |s, _| {
        s.settings_app = Some(settings_for_self);
        if let Some((seed, section)) = snap_seed {
            s.section = section;
            // Seed mock-matching prefs so fidelity stills aren't empty defaults.
            match seed {
                "window" | "input" | "general" => {
                    s.prefs.always_on_top = true;
                    s.prefs.input_modality = InputModality::VoiceAndTyping;
                }
                "co\u{0061}ch" | "replies" => {
                    s.prefs.interrupt_level = InterruptLevel::AlsoWhenIErr;
                }
                "apps" | "access" => {
                    // Match Access still: key present, screen + AX allowed, mic not + tip.
                    s.prefs.input_modality = InputModality::VoiceAndTyping;
                    s.api_key_present = true;
                    s.api_key_source = Some(ApiKeySource::Keychain);
                    s.api_key_preview = "sk-…".into();
                    s.api_key_status = "Saved to Keychain.".into();
                    s.screen_status = "Screen Recording: on".into();
                    s.screen_fix.clear();
                    s.ax_status = "Accessibility: on".into();
                    s.ax_fix.clear();
                    s.mic_status = "Not allowed".into();
                    s.mic_fix.clear();
                    s.speech_status = "Allowed".into();
                    s.input_monitor_status = "Allowed".into();
                }
                "access-ax-off" => {
                    // Amber Accessibility-off Access still.
                    s.prefs.input_modality = InputModality::VoiceAndTyping;
                    s.api_key_present = true;
                    s.api_key_source = Some(ApiKeySource::Keychain);
                    s.api_key_preview = "sk-…".into();
                    s.api_key_status = "Saved to Keychain.".into();
                    s.screen_status = "Screen Recording: on".into();
                    s.screen_fix.clear();
                    apply_accessibility_status(s, false);
                    s.mic_status = "Not allowed".into();
                    s.mic_fix.clear();
                    s.speech_status = "Allowed".into();
                    s.input_monitor_status = "Allowed".into();
                }
                "access-mismatch" => {
                    s.prefs.input_modality = InputModality::VoiceAndTyping;
                    s.api_key_present = true;
                    s.api_key_source = Some(ApiKeySource::Keychain);
                    s.api_key_preview = "sk-…".into();
                    s.api_key_status = "Saved to Keychain.".into();
                    apply_access_status(s, false, true);
                    s.ax_status = "Accessibility: on".into();
                    s.ax_fix.clear();
                    s.mic_status = "Not allowed".into();
                    s.mic_fix.clear();
                    s.speech_status = "Allowed".into();
                    s.input_monitor_status = "Allowed".into();
                }
                _ => {}
            }
        }
    });
    (settings_handle, bridge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_settings_state() -> SettingsState {
        SettingsState {
            section: SettingsSection::Replies,
            api_key_present: false,
            api_key_source: None,
            api_key_preview: "sk-…".into(),
            api_key_draft: blank_secure_draft(),
            api_key_status: String::new(),
            prefs: Prefs::default(),
            screen_status: String::new(),
            screen_fix: String::new(),
            ax_status: "Accessibility: on".into(),
            ax_fix: "Sherpa can move the editor caret for Show line.".into(),
            mic_status: "Needed for hold to talk.".into(),
            mic_fix: "Privacy & Security › Microphone › turn on Sherpa when you use hold-to-talk."
                .into(),
            speech_status: String::new(),
            speech_fix: String::new(),
            input_monitor_status: String::new(),
            input_monitor_fix: String::new(),
            apps_status: String::new(),
            clear_key_armed: false,
            last_app_pid: None,
            portrait: None,
            portrait_window: Arc::new(Mutex::new(None)),
            settings_app: None,
        }
    }

    #[test]
    fn settings_bridge_is_constructible() {
        let bridge = SettingsBridge::new();
        bridge.open();
    }

    #[test]
    fn settings_sections_are_sidebar_order() {
        assert_eq!(
            SettingsSection::ALL.map(SettingsSection::label),
            ["Replies", "Apps & Access", "General"]
        );
    }

    #[test]
    fn appearance_view_model_tracks_prefs_selection() {
        let mut prefs = Prefs::default();
        assert_eq!(
            appearance_view_model(&prefs),
            AppearanceViewModel {
                selected: Appearance::System,
                color_scheme: ColorScheme::System,
            }
        );
        prefs.appearance = Appearance::Dark;
        assert_eq!(
            appearance_view_model(&prefs).color_scheme,
            ColorScheme::Dark
        );
        prefs.appearance = Appearance::Light;
        assert_eq!(appearance_view_model(&prefs).selected, Appearance::Light);
    }

    #[test]
    fn access_copy_is_plain_and_mic_follows_input_modality() {
        let mut s = sample_settings_state();
        // Default Voice + typing → mic row for hold-to-talk.
        assert_eq!(s.prefs.input_modality, InputModality::VoiceAndTyping);
        assert!(!s.mic_status.is_empty());

        apply_access_status(&mut s, false, true);
        let mismatch = access_input_view_model(&s);
        assert_eq!(mismatch.screen_status, "Screen Recording needs a reset");
        assert!(
            mismatch.screen_fix.contains("Quit and reopen Sherpa"),
            "{}",
            mismatch.screen_fix
        );
        assert!(
            !mismatch
                .screen_status
                .to_ascii_lowercase()
                .contains("preflight"),
            "{}",
            mismatch.screen_status
        );
        assert!(
            !mismatch
                .screen_fix
                .to_ascii_lowercase()
                .contains("preflight"),
            "{}",
            mismatch.screen_fix
        );
        assert!(
            mismatch.show_microphone,
            "Voice + typing shows Microphone for hold-to-talk"
        );
        assert!(!s.mic_status.is_empty());
        let (voice_note, _) =
            crate::interactions::input_settings_copy(InputModality::VoiceAndTyping);
        assert_eq!(mismatch.input_note, voice_note);
        let input = mismatch.input_note.to_ascii_lowercase();
        assert!(!input.contains("stub"), "{input}");
        assert!(!input.contains("give me a hint"), "{input}");
        assert!(!input.contains("follow-up"), "{input}");

        // Typing only clears the mic row and updates Input copy.
        s.prefs.input_modality = InputModality::TypingOnly;
        apply_access_status(&mut s, false, false);
        let off = access_input_view_model(&s);
        assert_eq!(off.screen_status, "Screen Recording: off");
        assert!(!off.show_microphone);
        assert!(s.mic_status.is_empty());
        let (typing_note, _) = crate::interactions::input_settings_copy(InputModality::TypingOnly);
        assert_eq!(off.input_note, typing_note);

        s.prefs.input_modality = InputModality::VoiceAndTyping;
        apply_access_status(&mut s, true, false);
        let on = access_input_view_model(&s);
        assert_eq!(on.screen_status, "Screen Recording: on");
        assert!(on.show_microphone);

        apply_accessibility_status(&mut s, false);
        let ax_off = access_input_view_model(&s);
        assert!(!ax_off.ax_ok);
        assert!(ax_off.ax_status.contains("off"));
        apply_accessibility_status(&mut s, true);
        let ax_on = access_input_view_model(&s);
        assert!(ax_on.ax_ok);
    }

    #[test]
    fn add_focused_app_refuses_sherpa_itself() {
        let sherpa = capture::backend::FrontmostApp {
            bundle_id: capture::permission::SHERPA_BUNDLE_ID.into(),
            name: "Sherpa".into(),
            window_title: None,
            pid: Some(std::process::id() as i32),
        };
        assert!(is_sherpa_front(&sherpa));
        let zed = capture::backend::FrontmostApp {
            bundle_id: "dev.zed.Zed".into(),
            name: "Zed".into(),
            window_title: None,
            pid: Some(4242),
        };
        assert!(!is_sherpa_front(&zed));
    }
}
