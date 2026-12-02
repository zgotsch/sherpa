//! Sherpa — macOS pair-coach companion.
//!
//! Allowlisted editors only → window capture → OpenAI Decisions
//! speak/skip (+ optional highlight) → commentary / transient attention overlay.

mod attention;
mod cadence;
mod capture;
mod coach;
mod harness;
mod openai;
mod overlay;
mod portrait;
mod secrets;
mod settings;
mod smoke_fake;
mod speech;
mod test_mode;
mod tray;
mod ui;

use std::sync::{Arc, Mutex};

use rune::{App, AppSpec, Titlebar, WindowHandle, WindowOptions};

use crate::coach::ControlFlags;
use crate::overlay::AttentionOverlay;
use crate::settings::SettingsBridge;
use crate::tray::StatusTray;
use crate::ui::{PrivacyStatus, State, view};

fn placeholder_state() -> State {
    State {
        paused: false,
        always_on_top: false,
        privacy: PrivacyStatus::Idle,
        comment: ui::PLACEHOLDER_COMMENT.to_string(),
        api_key_present: false,
        api_key_source: None,
        last_frontmost: None,
        window: Arc::new(Mutex::new(None)),
        flags: Arc::new(ControlFlags::default()),
        tray: StatusTray::new(),
        settings: SettingsBridge::new(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--smoke-fake") {
        std::process::exit(smoke_fake::run());
    }
    // Headless TCC preflight for packaging / dogfood checks (no UI, no prompt).
    if args.iter().any(|a| a == "--check-screen-permission") {
        let granted = capture::screen_recording_granted();
        println!(
            "screen_recording_granted={}",
            if granted { "true" } else { "false" }
        );
        std::process::exit(if granted { 0 } else { 1 });
    }
    // Diagnose Settings-on / preflight-off without prompting.
    if args.iter().any(|a| a == "--diagnose-screen-permission") {
        let gate = capture::PermissionPromptGate::default();
        print!("{}", capture::diagnose_screen_permission_report(&gate));
        let state = capture::screen_permission_state(&gate);
        std::process::exit(match state {
            capture::ScreenPermissionState::Granted => 0,
            capture::ScreenPermissionState::Missing => 1,
            capture::ScreenPermissionState::SettingsOnPreflightOff => 2,
        });
    }

    // Local dogfood: load gitignored `.env` (never logged). Keychain still preferred.
    secrets::load_dotenv();

    let window: Arc<Mutex<Option<WindowHandle>>> = Arc::new(Mutex::new(None));
    let window_for_ready = Arc::clone(&window);
    let flags = Arc::new(ControlFlags::default());
    let flags_for_init = Arc::clone(&flags);
    let status_tray = StatusTray::new();
    let tray_for_init = Arc::clone(&status_tray);
    let api_key_source = secrets::api_key_source();
    let api_key_present = api_key_source.is_some();

    let mut app = App::new(AppSpec::new(
        "Sherpa",
        ui::PORTRAIT_SIZE,
        placeholder_state,
        view,
    ))
    .init(move || State {
        paused: false,
        always_on_top: false,
        privacy: PrivacyStatus::Idle,
        comment: ui::PLACEHOLDER_COMMENT.to_string(),
        api_key_present,
        api_key_source,
        last_frontmost: None,
        window: Arc::clone(&window),
        flags: flags_for_init,
        tray: tray_for_init,
        // Replaced after settings::attach binds the real bridge into state.
        settings: SettingsBridge::new(),
    })
    .window_options(WindowOptions {
        always_on_top: false,
        resizable: true,
        min_size: Some(ui::PORTRAIT_MIN),
        max_size: Some(ui::PORTRAIT_MAX),
        ..Default::default()
    })
    // App-drawn titlebar: Rune hides the native bar, keeps traffic lights
    // vertically centered in the band, and honors `.window_drag()` regions.
    .titlebar(Titlebar::new(ui::TITLEBAR_H))
    // Tray keeps the process alive when the portrait is hidden or closed.
    .keep_running()
    .on_close(|s, _| {
        s.tray.set_portrait_visible(false, s.paused);
    })
    .on_ready(move |handle| {
        if let Ok(mut slot) = window_for_ready.lock() {
            *slot = Some(handle.clone());
        }
    });

    let (_settings_handle, settings_bridge) = settings::attach(&mut app);
    let settings_for_state = settings_bridge.clone();
    let settings_for_coach = settings_bridge.clone();
    let settings_for_tray = settings_bridge;
    // Ensure portrait state holds the live bridge (init ran with a placeholder).
    app.handle().update(move |s, _| {
        s.settings = settings_for_state;
        // Missing key → open Settings on first launch so dogfood isn't stuck Idle.
        if !s.api_key_present {
            s.settings.open();
        }
    });

    let attention = AttentionOverlay::attach(&mut app);
    let app_handle = app.handle();
    tray::attach(
        Arc::clone(&status_tray),
        app_handle.clone(),
        Arc::clone(&flags),
        settings_for_tray,
    );
    coach::spawn(app_handle, flags, attention, settings_for_coach);
    app.run();
}
