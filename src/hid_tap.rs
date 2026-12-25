//! Shared listen-only HID tap. Uses the same Input Monitoring grant as P1 shortcuts.
//!
//! Samples never include typed characters. Secure Event Input drops the sample.
//! `cfg(test)` builds do not install a live tap. `SHERPA_TEST_MODE` is isolation
//! only and still installs the real tap in the live binary.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::activity::event::HidSample;

static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);

/// True when the session CGEventTap is listening.
pub fn tap_active() -> bool {
    TAP_ACTIVE.load(Ordering::SeqCst)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn set_tap_active(active: bool) {
    TAP_ACTIVE.store(active, Ordering::SeqCst);
}

/// Install the shared session tap (shortcuts + activity HID). No-op in unit tests.
pub fn install() {
    if cfg!(test) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        static INSTALLED: AtomicBool = AtomicBool::new(false);
        if INSTALLED.swap(true, Ordering::SeqCst) {
            return;
        }
        macos::install();
    }
}

pub fn sample_from_key(keycode: u16, command: bool) -> HidSample {
    // ANSI: Z=6, Delete=51, Forward Delete=117. Never read unicode.
    if command && keycode == 6 {
        return HidSample::undo();
    }
    if keycode == 51 || keycode == 117 {
        return HidSample::delete();
    }
    HidSample::key()
}

#[cfg(target_os = "macos")]
mod macos {
    use super::sample_from_key;
    use crate::activity::event::{HidKind, HidSample};
    use crate::activity::macos::secure_input_enabled;
    use crate::activity::wake;
    use crate::hotkeys;
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
    use core_graphics::event::{
        CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
        EventField,
    };
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAST_PTR_MS: AtomicU64 = AtomicU64::new(0);

    pub fn install() {
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            vec![
                CGEventType::KeyDown,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::ScrollWheel,
                CGEventType::MouseMoved,
            ],
            |_proxy, etype, event| {
                if matches!(etype, CGEventType::KeyDown) {
                    let flags = event.get_flags();
                    let cmd =
                        flags.contains(core_graphics::event::CGEventFlags::CGEventFlagCommand);
                    let alt =
                        flags.contains(core_graphics::event::CGEventFlags::CGEventFlagAlternate);
                    let shift =
                        flags.contains(core_graphics::event::CGEventFlags::CGEventFlagShift);
                    let keycode =
                        event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
                    hotkeys::handle_global_key(keycode, cmd, alt, shift);
                    post_hid(sample_from_key(keycode, cmd));
                    return None;
                }
                match etype {
                    CGEventType::LeftMouseDown | CGEventType::RightMouseDown => {
                        post_hid(HidSample {
                            kind: HidKind::Click,
                            undo: false,
                            delete: false,
                            secure: false,
                        });
                    }
                    CGEventType::ScrollWheel => post_hid(HidSample::scroll()),
                    CGEventType::MouseMoved => {
                        let now = now_ms();
                        let prev = LAST_PTR_MS.load(Ordering::Relaxed);
                        if now.saturating_sub(prev) >= 250 {
                            LAST_PTR_MS.store(now, Ordering::Relaxed);
                            post_hid(HidSample::pointer());
                        }
                    }
                    _ => {}
                }
                None
            },
        );
        match tap {
            Ok(tap) => {
                if let Ok(source) = tap.mach_port.create_runloop_source(0) {
                    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
                    tap.enable();
                    std::mem::forget((tap, source));
                    crate::hid_tap::set_tap_active(true);
                    eprintln!("sherpa: HID tap installed");
                } else {
                    eprintln!("sherpa: HID tap run-loop source failed");
                }
            }
            Err(_) => {
                crate::hid_tap::set_tap_active(false);
                eprintln!("sherpa: HID tap needs Input Monitoring");
            }
        }
    }

    fn post_hid(mut sample: HidSample) {
        if wake::input_paused() {
            return;
        }
        sample.secure = secure_input_enabled();
        wake::push_hid(sample);
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}
