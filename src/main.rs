//! Sherpa — macOS companion.
//!
//! Allowlisted editors only → window capture → OpenAI Decisions
//! speak/skip (+ optional highlight) → commentary / transient attention overlay.

mod activity;
mod attention;
mod cadence;
mod capture;
mod coach;
mod debug;
mod e2e_control;
mod hid_tap;
mod hook_health;
mod edit_splice;
mod editor_bridge;
#[cfg(target_os = "macos")]
mod editor_ax;
mod harness;
mod hotkeys;
mod input_monitor;
mod interactions;
mod openai;
mod overlay;
mod portrait;
mod prefs;
mod secrets;
mod settings;
mod smoke_fake;
mod speech;
mod stt;
mod store;
mod test_mode;
mod theme;
mod tray;
mod ui;

#[cfg(test)]
mod pbt_core;

use std::sync::{Arc, Mutex};

use rune::{
    App, AppSpec, Key, KeyEvent, Modifier, Titlebar, Tx, WindowHandle, WindowOptions,
};

use crate::coach::ControlFlags;
use crate::interactions::ShortcutAction;
use crate::overlay::AttentionOverlay;
use crate::settings::SettingsBridge;
use crate::tray::StatusTray;
use crate::ui::{PrivacyStatus, State, view};

fn on_portrait_key(s: &mut State, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    // Hold-to-talk: Right Option press/release (gated by Input modality).
    // Real path: on-device STT → queue_ask only for non-empty RealSpeech.
    // SHERPA_VOICE_DEMO=1: labelled demo listening that never sends.
    if let Key::Modifier {
        modifier: Modifier::AltRight,
        pressed,
    } = &ev.key
    {
        let modality = prefs::current().input_modality;
        if *pressed {
            let blocked = s.flags.blocks_outbound() || s.privacy.permission_blocked();
            match interactions::begin_hold(
                &mut s.ix,
                modality,
                s.paused,
                blocked,
                interactions::voice_demo_enabled(),
            ) {
                interactions::HoldOutcome::Ignored => return false,
                interactions::HoldOutcome::NoticeOnly => {
                    if let Some(notice) = s.ix.voice_notice.clone() {
                        s.set_notice(notice);
                    }
                    return true;
                }
                interactions::HoldOutcome::DemoListening => {
                    interactions::demo_hear_progress(&mut s.ix, 12);
                    if let Some(notice) = s.ix.voice_notice.clone() {
                        s.set_notice(notice);
                    }
                    return true;
                }
                interactions::HoldOutcome::StartStt => {
                    // Mic / speech prompt only on first use (undetermined).
                    if stt::mic_permission().needs_permission() {
                        stt::request_permissions_if_needed();
                    }
                    if !stt::on_device_available() {
                        let notice = stt::StartError::OnDeviceUnavailable.notice();
                        interactions::abort_hold_start(&mut s.ix, notice.clone());
                        s.set_notice(notice);
                        return true;
                    }
                    let handle = ui::portrait_app_handle();
                    let start = stt::start_listening(Box::new(move |partial| {
                        if let Some(handle) = handle.as_ref() {
                            let text = partial;
                            handle.update(move |s, _| {
                                interactions::set_heard(&mut s.ix, text);
                            });
                        }
                    }));
                    match start {
                        Ok(()) => {
                            s.clear_notice();
                        }
                        Err(err) => {
                            let notice = err.notice();
                            interactions::abort_hold_start(&mut s.ix, notice.clone());
                            s.set_notice(notice);
                        }
                    }
                    return true;
                }
            }
        }
        let stt_stop = if s.ix.stt_active || stt::is_listening() {
            Some(stt::stop_listening())
        } else {
            None
        };
        let release = interactions::finish_listening(&mut s.ix, stt_stop);
        match release {
            interactions::ListenRelease::DemoPreview { .. } => {
                s.set_notice("Voice demo ended — nothing was sent.");
            }
            interactions::ListenRelease::Nothing => {}
            interactions::ListenRelease::RealSpeech { heard } => {
                // Only real speech may Ask. queue_ask → force_speak → attempt_outbound_turn.
                let release = interactions::ListenRelease::RealSpeech {
                    heard: heard.clone(),
                };
                if interactions::may_send_heard_as_ask(&release) {
                    if s.paused {
                        s.set_notice(ui::ASK_PAUSED);
                    } else {
                        s.ask_draft = rune::TextEdit::new(heard);
                        ui::queue_ask(s);
                    }
                }
            }
        }
        return true;
    }

    let escape = matches!(ev.key, Key::Escape);
    if escape && s.ix.listening {
        ui::cancel_listening_from_key(s);
        return true;
    }
    // Bare ↵ / esc never fire Show line or Dismiss — those chords are global.
    let enter = matches!(ev.key, Key::Enter);
    let (letter_l, period) = match &ev.key {
        Key::Command(ch) => (ch.eq_ignore_ascii_case(&'l'), *ch == '.'),
        Key::Text(t) => (t.eq_ignore_ascii_case("l"), t == "."),
        _ => (false, false),
    };
    let cmd = ev.mods.cmd;
    let alt = ev.mods.alt;
    let shift = ev.mods.shift;
    match interactions::shortcut_action(
        hotkeys::ShortcutKeys {
            enter,
            escape,
            period,
            letter_l,
            cmd,
            alt,
            shift,
        },
        s.ix.open.as_ref(),
    ) {
        ShortcutAction::ShowLine => {
            ui::action_show_line(s);
            true
        }
        ShortcutAction::DismissOrDecline => {
            ui::action_dismiss_or_decline(s);
            true
        }
        ShortcutAction::Allow => {
            ui::action_allow_edit(s);
            true
        }
        ShortcutAction::None => false,
    }
}

fn placeholder_state() -> State {
    State {
        paused: false,
        always_on_top: false,
        privacy: PrivacyStatus::Idle,
        notice: Some(ui::FIRST_RUN_COPY.to_string()),
        history: Vec::new(),
        history_expanded: false,
        history_row_expanded: None,
        place_edit: rune::TextEdit::new(""),
        place_prompted: false,
        place_user_set: false,
        ask_draft: rune::TextEdit::new(""),
        api_key_present: false,
        api_key_source: None,
        last_frontmost: None,
        last_editor_pid: None,
        ix: interactions::InteractionState::default(),
        attention: None,
        window: Arc::new(Mutex::new(None)),
        flags: Arc::new(ControlFlags::default()),
        tray: StatusTray::new(),
        settings: SettingsBridge::new(),
        debug: debug::DebugSnapshot::default(),
        debug_expanded: true,
        debug_preview: false,
        hook_banner_preview: None,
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
        std::process::exit(capture::diagnose_exit_code(state));
    }

    // Local dogfood: load gitignored `.env` (never logged). Keychain still preferred.
    secrets::load_dotenv();
    let prefs = prefs::init();
    let saved_place = store::load_your_place();
    let saved_history = store::load_history();
    let first_run_notice = if saved_history.is_empty() {
        Some(ui::FIRST_RUN_COPY.to_string())
    } else {
        None
    };

    let window: Arc<Mutex<Option<WindowHandle>>> = Arc::new(Mutex::new(None));
    let window_for_ready = Arc::clone(&window);
    let window_for_settings = Arc::clone(&window);
    let window_for_init = Arc::clone(&window);
    let flags = Arc::new(ControlFlags::default());
    let flags_for_init = Arc::clone(&flags);
    let status_tray = StatusTray::new();
    let tray_for_init = Arc::clone(&status_tray);
    let api_key_source = secrets::api_key_source();
    let api_key_present = api_key_source.is_some();
    let always_on_top = prefs.always_on_top;
    let window_position = prefs.window_position;
    let color_scheme = prefs.appearance.color_scheme();

    let app = App::new(AppSpec {
        on_key: Some(on_portrait_key),
        scenes: &[
            ("populated", ui::scene_populated),
            ("populated-expanded", ui::scene_populated_expanded),
            ("edit-request", ui::scene_edit_request),
            ("applied", ui::scene_applied),
            ("show-line", ui::scene_show_line),
            ("voice-honest", ui::scene_voice_honest),
            ("voice-demo", ui::scene_voice_demo),
            ("voice-listening", ui::scene_voice_listening),
            ("paused", ui::scene_paused),
            ("missing-key", ui::scene_missing_key),
            ("network", ui::scene_network),
            ("capture", ui::scene_capture),
            ("debug", ui::scene_debug),
            ("os-hook", ui::scene_os_hook),
            ("screen-recording", ui::scene_screen_recording),
        ],
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        ..AppSpec::new("Sherpa", ui::PORTRAIT_SIZE, placeholder_state, view)
    })
    .init(move || {
        let mut ix = interactions::InteractionState::default();
        if let Some(last) = saved_history.last()
            && !last.body.starts_with("You asked:")
            && !last.body.starts_with("You said:")
        {
            let tag = if last.attention {
                interactions::SpeakTag::Mistake
            } else {
                interactions::SpeakTag::Answer
            };
            ix = interactions::InteractionState::from_history_tail(
                &last.body,
                last.attention,
                tag,
            );
        }
        State {
            paused: false,
            always_on_top,
            privacy: PrivacyStatus::Idle,
            notice: first_run_notice,
            history: saved_history,
            history_expanded: false,
        history_row_expanded: None,
            place_edit: rune::TextEdit::new(saved_place.place.clone()),
            place_prompted: saved_place.prompted,
            place_user_set: saved_place.user_set,
            ask_draft: rune::TextEdit::new(""),
            api_key_present,
            api_key_source,
            last_frontmost: None,
            last_editor_pid: None,
            ix,
            attention: None,
            window: window_for_init,
            flags: flags_for_init,
            tray: tray_for_init,
            // Replaced after settings::attach binds the real bridge into state.
            settings: SettingsBridge::new(),
            debug: debug::DebugSnapshot::default(),
            debug_expanded: true,
            debug_preview: false,
            hook_banner_preview: None,
        }
    })
    // Right ⌥ press/release reaches on_key for hold-to-talk.
    .modifier_keys()
    .color_scheme(color_scheme)
    .window_options(WindowOptions {
        always_on_top,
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
    .on_focus(|s, focused, _| {
        if !focused {
            // Resign-key / deactivate: no AltRight key-up — stop STT + listening chrome.
            interactions::halt_in_flight_hold(&mut s.ix);
        }
    })
    .on_visibility(|s, visible, _| {
        if !visible {
            interactions::halt_in_flight_hold(&mut s.ix);
        }
    })
    .on_close(|s, _| {
        interactions::halt_in_flight_hold(&mut s.ix);
        s.tray.set_portrait_visible(false, s.paused);
    });

    let app_for_ready = app.handle();
    let mut app = app.on_ready(move |handle| {
        hotkeys::install_global_monitor();
        hid_tap::install();
        activity::install_live();
        hook_health::spawn_retry_poll();
        handle.set_always_on_top(always_on_top);
        portrait::place_startup(handle, &app_for_ready, window_position);
        if let Ok(mut slot) = window_for_ready.lock() {
            *slot = Some(handle.clone());
        }
    });

    let (_settings_handle, settings_bridge) = settings::attach(&mut app, window_for_settings);
    let settings_for_state = settings_bridge.clone();
    let settings_for_coach = settings_bridge.clone();
    let settings_for_tray = settings_bridge;
    // Ensure portrait state holds the live bridge (init ran with a placeholder).
    app.handle().update(move |s, _| {
        s.settings = settings_for_state;
        // Missing key → open Settings on first launch so dogfood isn't stuck Idle.
        if !s.api_key_present {
            s.settings.open_apps_access();
        }
    });

    let attention = AttentionOverlay::attach(&mut app);
    let attention_for_state = attention.clone();
    app.handle().update(move |s, _| {
        s.attention = Some(attention_for_state);
    });
    let app_handle = app.handle();
    ui::bind_portrait_app(app_handle.clone());
    tray::attach(
        Arc::clone(&status_tray),
        app_handle.clone(),
        Arc::clone(&flags),
        settings_for_tray,
    );
    e2e_control::install(
        app_handle.clone(),
        Arc::clone(&flags),
        Arc::clone(&status_tray),
    );
    coach::spawn(app_handle, flags, attention, settings_for_coach);
    app.run();
}
