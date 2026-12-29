//! Test-mode control socket for the live-app E2E suite.
//!
//! Honored only when `SHERPA_TEST_MODE=1`, `SHERPA_E2E=1`, and
//! `SHERPA_E2E_CONTROL` is a Unix socket path. Does not skip live observers,
//! capture, or the decide loop — it is a scriptable stand-in for tray Pause /
//! Ask Sherpa.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use rune::AppHandle;
use serde_json::{Value, json};

use crate::coach::ControlFlags;
use crate::tray::StatusTray;
use crate::ui::{self, State};

struct ControlCtx {
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    tray: Arc<StatusTray>,
}

static CTX: OnceLock<ControlCtx> = OnceLock::new();

fn e2e_enabled() -> bool {
    matches!(
        std::env::var("SHERPA_E2E")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn e2e_control_path() -> Option<String> {
    if !crate::test_mode::enabled() || !e2e_enabled() {
        return None;
    }
    std::env::var("SHERPA_E2E_CONTROL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Bind the E2E control socket when the live suite asked for one.
pub fn install(handle: AppHandle<State>, flags: Arc<ControlFlags>, tray: Arc<StatusTray>) {
    let Some(path) = e2e_control_path() else {
        return;
    };
    let _ = CTX.set(ControlCtx {
        handle,
        flags,
        tray,
    });
    let _ = std::fs::remove_file(&path);
    thread::Builder::new()
        .name("sherpa-e2e-control".into())
        .spawn(move || serve(&path))
        .ok();
}

fn serve(path: &str) {
    let listener = match UnixListener::bind(path) {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("sherpa: e2e control bind failed ({path}): {err}");
            return;
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            eprintln!("sherpa: e2e control chmod 0600 failed ({path}): {err}");
        }
    }
    eprintln!("sherpa: e2e control listening on {path}");
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                if let Err(err) = handle_client(stream) {
                    eprintln!("sherpa: e2e control client error: {err}");
                }
            }
            Err(err) => eprintln!("sherpa: e2e control accept failed: {err}"),
        }
    }
}

fn handle_client(stream: UnixStream) -> Result<(), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let reply = dispatch(line.trim());
    let mut stream = stream;
    writeln!(stream, "{reply}").map_err(|e| e.to_string())?;
    Ok(())
}

fn dispatch(line: &str) -> String {
    if line.is_empty() {
        return err_json("empty command");
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(_) => {
            // Bare verbs stay usable from shell one-liners.
            json!({ "cmd": line })
        }
    };
    let cmd = value
        .get("cmd")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match cmd.as_str() {
        "status" => status_json(),
        "pause" => set_paused(true),
        "resume" => set_paused(false),
        "hide" => hide_portrait(),
        "show" => show_portrait(),
        "nudge_portrait" => nudge_portrait(&value),
        "toggle_always_on_top" => toggle_always_on_top(),
        "set_window_position" => set_window_position(&value),
        "seed_history" => seed_history(),
        "toggle_history" => toggle_history(),
        "comment" | "ask" => {
            let question = value
                .get("question")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            queue_comment(question)
        }
        "set_interrupt" => {
            let level = value
                .get("level")
                .and_then(|v| v.as_str())
                .unwrap_or("also_when_stuck");
            set_interrupt(level)
        }
        "quit" => quit_app(),
        "drop_hid_tap" => drop_hid_tap(),
        "release_hook_retry" => release_hook_retry(),
        other => err_json(&format!("unknown command {other}")),
    }
}

fn ctx() -> Option<&'static ControlCtx> {
    CTX.get()
}

fn status_json() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let history = crate::store::load_history();
    let last_history = history.last().map(|h| h.body.clone());
    let history_bodies: Vec<String> = history.iter().map(|h| h.body.clone()).collect();
    json!({
        "ok": true,
        "pid": std::process::id(),
        "paused": ctx.flags.paused(),
        "install_live": crate::activity::live_installed(),
        "hid_tap": crate::hid_tap::tap_active(),
        "ax_observer": crate::activity::observer_attached(),
        "watched_pid": crate::activity::watched_editor_pid(),
        "activity_rows": crate::store::activity_buffer_len(),
        "activity": crate::store::activity_buffer_snapshot(),
        "history_len": history.len(),
        "last_history": last_history,
        "history": history_bodies,
        "inset": ui::live_titlebar().map(|c| c.inset),
        "title_x": ui::live_titlebar().map(|c| c.title_x),
        "layout": layout_status_json(),
        "visible": ctx.handle.is_visible(),
        "window_position": window_position_wire(crate::prefs::current().window_position),
        "always_on_top": crate::prefs::current().always_on_top,
        "history_expanded": ui::live_history().0,
        "history_toggle": ui::live_history().1,
        "interrupt": interrupt_wire(crate::prefs::interrupt_level()),
        "tcc": {
            "accessibility": accessibility_trusted(),
            "screen_recording": crate::capture::screen_recording_granted(),
            "input_monitoring": crate::hid_tap::tap_active(),
            "input_monitoring_granted": crate::input_monitor::granted(),
            "hid_tap": crate::hid_tap::tap_active(),
        },
        "hooks": hook_status_json(),
        "allowlist": crate::capture::allowlist::current()
            .into_iter()
            .map(|a| a.bundle_id)
            .collect::<Vec<_>>(),
        "debug_enabled": crate::debug::enabled(),
        "debug": crate::debug::live_snapshot().to_json(),
    })
    .to_string()
}

fn interrupt_wire(level: crate::prefs::InterruptLevel) -> &'static str {
    match level {
        crate::prefs::InterruptLevel::OnlyWhenAsked => "only_when_asked",
        crate::prefs::InterruptLevel::AlsoWhenStuck => "also_when_stuck",
        crate::prefs::InterruptLevel::AlsoWhenIErr => "also_when_i_err",
    }
}

fn rect_json(rect: Option<[f32; 4]>) -> Value {
    match rect {
        Some([x, y, w, h]) => json!({ "x": x, "y": y, "w": w, "h": h }),
        None => Value::Null,
    }
}

fn layout_status_json() -> Value {
    let layout = ui::live_layout();
    json!({
        "titlebar": rect_json(layout.titlebar),
        "banner": rect_json(layout.banner),
        "place": rect_json(layout.place),
        "banner_visible": layout.banner_visible,
        "inset_leading": layout.inset_leading,
        "inset_height": layout.inset_height,
    })
}

fn hook_status_json() -> Value {
    let health = crate::hook_health::HookHealth::live();
    let banner = health.portrait_banner();
    json!({
        "hid_tap": health.hid_tap_active,
        "input_monitoring": health.input_monitoring_granted,
        "accessibility": health.accessibility_trusted,
        "ax_observer": health.ax_observer_attached,
        "watched_pid": health.watched_pid,
        "hid_dead": health.hid_dead(),
        "ax_dead": health.ax_dead(),
        "banner": banner.map(|b| b.kind.wire()),
        "banner_hint": banner.map(|b| b.hint),
        "banner_action": banner.map(|b| b.action.label()),
        "debug_gates": health.debug_gates(),
    })
}

fn accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::editor_ax::accessibility_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn release_hook_retry() -> String {
    crate::hid_tap::hold_retry(false);
    if let Some(ctx) = ctx() {
        // CGEventTap must be reinstalled on the UI/main run loop.
        ctx.handle.update_urgent(|_, _| {
            crate::hook_health::retry_live_hooks();
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline && !crate::hid_tap::tap_active() {
            thread::sleep(Duration::from_millis(20));
        }
    }
    json!({
        "ok": true,
        "hid_tap": crate::hid_tap::tap_active(),
    })
    .to_string()
}

fn drop_hid_tap() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let disabled = crate::hid_tap::disable_live_tap();
    ctx.handle.update_urgent(|_, _| {});
    json!({
        "ok": true,
        "disabled": disabled,
        "hid_tap": crate::hid_tap::tap_active(),
        "banner": crate::hook_health::HookHealth::live()
            .portrait_banner()
            .map(|b| b.kind.wire()),
    })
    .to_string()
}

fn set_paused(paused: bool) -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    ctx.flags.paused.store(paused, Ordering::Relaxed);
    if paused {
        crate::activity::set_input_paused(true);
        crate::activity::discard_queued_live();
        crate::speech::speaker().stop();
    }
    crate::activity::notify_control();
    ctx.tray.refresh_menu(paused);
    ctx.handle.update(move |s, _| {
        s.paused = paused;
        if paused {
            crate::interactions::halt_in_flight_hold(&mut s.ix);
        }
    });
    json!({ "ok": true, "paused": paused }).to_string()
}

fn queue_comment(question: Option<String>) -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let slot = Arc::new(std::sync::Mutex::new(None::<String>));
    let slot_for_ui = Arc::clone(&slot);
    ctx.handle.update(move |s, _| {
        if let Some(q) = question {
            s.ask_draft = rune::TextEdit::new(q);
        }
        ui::queue_ask(s);
        *slot_for_ui.lock().unwrap_or_else(|e| e.into_inner()) = s.notice.clone();
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if ctx.flags.force_speak_pending() || ctx.flags.paused() {
            break;
        }
        if slot.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let notice = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
    json!({
        "ok": true,
        "force_speak": ctx.flags.force_speak_pending(),
        "paused": ctx.flags.paused(),
        "notice": notice,
    })
    .to_string()
}

fn set_interrupt(level: &str) -> String {
    let parsed = match level {
        "only_when_asked" => crate::prefs::InterruptLevel::OnlyWhenAsked,
        "also_when_stuck" => crate::prefs::InterruptLevel::AlsoWhenStuck,
        "also_when_i_err" | "also_when_mistake" => crate::prefs::InterruptLevel::AlsoWhenIErr,
        other => return err_json(&format!("unknown interrupt {other}")),
    };
    crate::prefs::update(|p| p.interrupt_level = parsed);
    json!({ "ok": true, "interrupt": interrupt_wire(parsed) }).to_string()
}

fn hide_portrait() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    ctx.handle.hide();
    ctx.tray.set_portrait_visible(false, ctx.flags.paused());
    json!({ "ok": true, "hidden": true }).to_string()
}

fn show_portrait() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    ctx.handle.show();
    ctx.tray.set_portrait_visible(true, ctx.flags.paused());
    json!({ "ok": true, "hidden": false }).to_string()
}

fn window_position_wire(position: crate::prefs::WindowPosition) -> &'static str {
    match position {
        crate::prefs::WindowPosition::BottomRight => "bottom_right",
        crate::prefs::WindowPosition::BottomLeft => "bottom_left",
        crate::prefs::WindowPosition::TopRight => "top_right",
        crate::prefs::WindowPosition::TopLeft => "top_left",
    }
}

fn parse_window_position(name: &str) -> Option<crate::prefs::WindowPosition> {
    match name {
        "bottom_right" => Some(crate::prefs::WindowPosition::BottomRight),
        "bottom_left" => Some(crate::prefs::WindowPosition::BottomLeft),
        "top_right" => Some(crate::prefs::WindowPosition::TopRight),
        "top_left" => Some(crate::prefs::WindowPosition::TopLeft),
        _ => None,
    }
}

/// AppKit origin nudge — same Rune-side effect as a titlebar drag: the window
/// moves, and a stored `place()` request is left untouched.
fn nudge_portrait(value: &Value) -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let dx = value.get("dx").and_then(|v| v.as_f64()).unwrap_or(-180.0);
    let dy = value.get("dy").and_then(|v| v.as_f64()).unwrap_or(140.0);
    let slot = Arc::new(std::sync::Mutex::new(None::<bool>));
    let slot_ui = Arc::clone(&slot);
    ctx.handle.update(move |s, _| {
        *slot_ui.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(crate::portrait::nudge_origin(&s.window, dx, dy));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    match *slot.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(true) => json!({ "ok": true, "nudged": true, "dx": dx, "dy": dy }).to_string(),
        Some(false) => err_json("portrait window missing"),
        None => err_json("nudge_portrait timed out"),
    }
}

fn settings_bridge() -> Option<crate::settings::SettingsBridge> {
    let ctx = ctx()?;
    let slot = Arc::new(std::sync::Mutex::new(
        None::<crate::settings::SettingsBridge>,
    ));
    let slot_ui = Arc::clone(&slot);
    ctx.handle.update(move |s, _| {
        *slot_ui.lock().unwrap_or_else(|e| e.into_inner()) = Some(s.settings.clone());
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if let Some(bridge) = slot.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Some(bridge);
        }
        thread::sleep(Duration::from_millis(20));
    }
    None
}

fn toggle_always_on_top() -> String {
    let Some(bridge) = settings_bridge() else {
        return err_json("settings bridge missing");
    };
    match bridge.toggle_always_on_top() {
        Some(on) => json!({ "ok": true, "always_on_top": on }).to_string(),
        None => err_json("toggle_always_on_top timed out"),
    }
}

fn set_window_position(value: &Value) -> String {
    let name = value
        .get("position")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let Some(parsed) = parse_window_position(&name) else {
        return err_json(&format!("unknown window position {name}"));
    };
    let Some(bridge) = settings_bridge() else {
        return err_json("settings bridge missing");
    };
    if bridge.set_window_position(parsed) {
        json!({ "ok": true, "window_position": window_position_wire(parsed) }).to_string()
    } else {
        err_json("set_window_position timed out")
    }
}

fn seed_history() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let slot = Arc::new(std::sync::Mutex::new(None::<(usize, bool, Option<String>)>));
    let slot_for_ui = Arc::clone(&slot);
    ctx.handle.update(move |s, _| {
        ui::scene_populated(s);
        s.history_expanded = false;
        crate::store::replace_history(&s.history);
        *slot_for_ui.lock().unwrap_or_else(|e| e.into_inner()) = Some((
            s.history.len(),
            s.history_expanded,
            ui::history_toggle_label(s),
        ));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    match slot.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some((len, expanded, toggle)) => json!({
            "ok": true,
            "history_len": len,
            "history_expanded": expanded,
            "history_toggle": toggle,
        })
        .to_string(),
        None => err_json("seed_history timed out"),
    }
}

fn toggle_history() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    let slot = Arc::new(std::sync::Mutex::new(None::<(bool, bool, Option<String>)>));
    let slot_for_ui = Arc::clone(&slot);
    ctx.handle.update(move |s, _| {
        let pressed = ui::toggle_history_expanded(s);
        *slot_for_ui.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((pressed, s.history_expanded, ui::history_toggle_label(s)));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if slot.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    match slot.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        Some((true, expanded, toggle)) => json!({
            "ok": true,
            "history_expanded": expanded,
            "history_toggle": toggle,
        })
        .to_string(),
        Some((false, _, _)) => err_json("history toggle is not visible"),
        None => err_json("toggle_history timed out"),
    }
}

fn quit_app() -> String {
    let Some(ctx) = ctx() else {
        return err_json("control context missing");
    };
    ctx.handle.quit();
    json!({ "ok": true, "quit": true }).to_string()
}

fn err_json(message: &str) -> String {
    json!({ "ok": false, "error": message }).to_string()
}
