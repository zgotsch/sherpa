//! Portrait window presentation helpers.
//!
//! When an allowlisted editor becomes focused we raise Sherpa with
//! `NSWindow::orderFrontRegardless` so it comes forward **without** becoming
//! key or activating the app (keyboard stays in the watched editor).
//!
//! Rune `show()` always re-applies a stored `place()` request, even when the
//! window is already visible. Startup corner placement is therefore one-shot:
//! after the first `place`, the current frame is frozen with
//! `set_logical_position`, which clears Rune's stored placement.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use rune::raw_window_handle::RawWindowHandle;
use rune::{AppHandle, WindowHandle};

use crate::prefs::WindowPosition;
use crate::ui::State;

/// How `raise_without_focus` should bring the portrait forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RaisePlan {
    /// Window is hidden: Rune `show()` (no focus) then `orderFrontRegardless`.
    ShowThenOrderFront,
    /// Window is already visible: raise only. `show()` would re-place it.
    OrderFrontOnly,
}

/// Visible portraits must not go through Rune `show()`, which always runs
/// `RevealEffect::Place` and would snap a dragged window back to the corner.
pub(crate) fn raise_plan(visible: bool) -> RaisePlan {
    if visible {
        RaisePlan::OrderFrontOnly
    } else {
        RaisePlan::ShowThenOrderFront
    }
}

/// Raise the portrait above other windows without stealing keyboard focus.
///
/// Safe to call from the decide-loop thread: work is queued onto the UI thread.
/// Calls Rune `show()` only when the window is hidden. An already-visible
/// portrait is raised with `orderFrontRegardless` alone.
pub fn raise_without_focus(handle: &AppHandle<State>) {
    if raise_plan(handle.is_visible()) == RaisePlan::ShowThenOrderFront {
        handle.show();
    }
    handle.update(|s, _| {
        raise_window_handle(&s.window);
        s.tray.set_portrait_visible(true, s.paused);
    });
}

/// Place the portrait in the Settings corner, then freeze that frame so later
/// `show`, tray Show, E2E `show`, and display-scale changes keep a user drag.
pub fn place_startup(window: &WindowHandle, app: &AppHandle<State>, position: WindowPosition) {
    window.place(rune::DisplayTarget::Primary, position.overlay_placement());
    freeze_placement_after_place(app.clone());
}

/// Place the portrait at `position` (Settings → Window) and freeze afterwards
/// so a later drag still survives `show`.
pub fn place_corner(
    window: &WindowHandle,
    app: Option<&AppHandle<State>>,
    position: WindowPosition,
) {
    window.place(rune::DisplayTarget::Primary, position.overlay_placement());
    if let Some(app) = app {
        freeze_placement_after_place(app.clone());
    }
}

/// After Rune applies `place()`, pin the current origin with
/// `set_logical_position`. That call clears the stored overlay placement.
///
/// Freeze runs on a later UI turn: `place` and `set_logical_position` collapse
/// in one drain, and a same-turn freeze would cancel the corner placement.
pub fn freeze_placement_after_place(app: AppHandle<State>) {
    let _ = thread::Builder::new()
        .name("sherpa-place-freeze".into())
        .spawn(move || {
            thread::sleep(Duration::from_millis(80));
            for _ in 0..40 {
                if freeze_once(&app) {
                    return;
                }
                thread::sleep(Duration::from_millis(25));
            }
        });
}

fn freeze_once(app: &AppHandle<State>) -> bool {
    let slot = Arc::new(Mutex::new(None::<bool>));
    let slot_ui = Arc::clone(&slot);
    app.update(move |s, _| {
        let froze = freeze_window_slot(&s.window);
        *slot_ui.lock().unwrap_or_else(|e| e.into_inner()) = Some(froze);
    });
    let deadline = Instant::now() + Duration::from_millis(400);
    while Instant::now() < deadline {
        if let Some(froze) = *slot.lock().unwrap_or_else(|e| e.into_inner()) {
            return froze;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

fn freeze_window_slot(slot: &Arc<Mutex<Option<WindowHandle>>>) -> bool {
    let Ok(guard) = slot.lock() else {
        return false;
    };
    let Some(window) = guard.as_ref() else {
        return false;
    };
    freeze_window_handle(window)
}

/// Read the live frame and pin it. Must run on the UI thread (`placement()`).
pub(crate) fn freeze_window_handle(window: &WindowHandle) -> bool {
    let Some(placement) = window.placement() else {
        return false;
    };
    window.set_logical_position(placement.logical_position());
    true
}

/// Move the portrait by AppKit origin without going through Rune
/// `set_position` / `set_logical_position`, so a stored `place()` would still
/// be live — the same situation as a titlebar drag.
#[cfg(target_os = "macos")]
pub fn nudge_origin(slot: &Arc<Mutex<Option<WindowHandle>>>, dx: f64, dy: f64) -> bool {
    let Ok(guard) = slot.lock() else {
        return false;
    };
    let Some(window) = guard.as_ref() else {
        return false;
    };
    nudge_nswindow(window, dx, dy)
}

#[cfg(not(target_os = "macos"))]
pub fn nudge_origin(slot: &Arc<Mutex<Option<WindowHandle>>>, dx: f64, dy: f64) -> bool {
    let _ = (slot, dx, dy);
    false
}

fn raise_window_handle(slot: &Arc<Mutex<Option<WindowHandle>>>) {
    let Ok(guard) = slot.lock() else {
        return;
    };
    let Some(window) = guard.as_ref() else {
        return;
    };
    #[cfg(target_os = "macos")]
    {
        order_front_regardless(window);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
    }
}

#[cfg(target_os = "macos")]
fn with_ns_window(window: &WindowHandle, f: impl FnOnce(&objc2_app_kit::NSWindow)) {
    use objc2::rc::Retained;
    use objc2_app_kit::NSView;

    let _ = window.with_raw_handle(|handle| {
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return;
        };
        // SAFETY: winit's AppKit handle holds a live NSView* for this window.
        let Some(view) = (unsafe { Retained::<NSView>::retain(appkit.ns_view.as_ptr().cast()) })
        else {
            return;
        };
        let Some(ns_window) = view.window() else {
            return;
        };
        f(&ns_window);
    });
}

#[cfg(target_os = "macos")]
fn order_front_regardless(window: &WindowHandle) {
    with_ns_window(window, |ns_window| {
        ns_window.orderFrontRegardless();
    });
}

#[cfg(target_os = "macos")]
fn nudge_nswindow(window: &WindowHandle, dx: f64, dy: f64) -> bool {
    use objc2_foundation::{NSPoint, NSRect};

    let mut moved = false;
    with_ns_window(window, |ns_window| {
        let frame: NSRect = ns_window.frame();
        let origin = NSPoint {
            x: frame.origin.x + dx,
            y: frame.origin.y + dy,
        };
        ns_window.setFrameOrigin(origin);
        moved = true;
    });
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raise_without_focus_is_linked() {
        let _ = super::raise_without_focus as fn(&rune::AppHandle<crate::ui::State>);
    }

    #[test]
    fn visible_portrait_raises_without_rune_show() {
        assert_eq!(raise_plan(true), RaisePlan::OrderFrontOnly);
        assert_eq!(raise_plan(false), RaisePlan::ShowThenOrderFront);
    }

    #[test]
    fn freeze_window_handle_is_linked() {
        let _ = super::freeze_window_handle as fn(&rune::WindowHandle) -> bool;
        let _ = super::place_startup
            as fn(&rune::WindowHandle, &rune::AppHandle<crate::ui::State>, WindowPosition);
    }
}
