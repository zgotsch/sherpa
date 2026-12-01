//! Portrait window presentation helpers.
//!
//! When an allowlisted editor becomes frontmost we raise Sherpa with
//! `NSWindow::orderFrontRegardless` so it comes forward **without** becoming
//! key or activating the app (keyboard stays in the watched editor).

use std::sync::{Arc, Mutex};

use rune::raw_window_handle::RawWindowHandle;
use rune::{AppHandle, WindowHandle};

use crate::ui::State;

/// Raise the portrait above other windows without stealing keyboard focus.
///
/// Safe to call from the coach thread: work is queued onto the UI thread.
/// Uses Rune `show()` (OrderIn focus:false when hidden/missing) plus a direct
/// `orderFrontRegardless` so an already-visible-but-covered portrait also rises.
pub fn raise_without_focus(handle: &AppHandle<State>) {
    handle.show();
    handle.update(|s, _| {
        raise_window_handle(&s.window);
        s.tray
            .set_portrait_visible(true, s.muted, s.paused);
    });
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
fn order_front_regardless(window: &WindowHandle) {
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
        ns_window.orderFrontRegardless();
    });
}

#[cfg(test)]
mod tests {
    //! Features: F1/F5 raise-without-focus helper is present for coach wiring.
    #[test]
    fn raise_without_focus_is_linked() {
        // Compile-time presence check; runtime needs a live WindowHandle on the UI thread.
        let _ = super::raise_without_focus as fn(&rune::AppHandle<crate::ui::State>);
    }
}
