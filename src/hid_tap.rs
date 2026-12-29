//! Shared listen-only HID tap. Uses the same Input Monitoring grant as P1 shortcuts.
//!
//! Samples never include typed characters. Secure Event Input drops the sample.
//! `cfg(test)` builds do not install a live tap. `SHERPA_TEST_MODE` is isolation
//! only and still installs the real tap in the live binary.
//!
//! A failed `CGEventTap::new` is not a permanent dead-end: the UI/main run loop
//! retries once Input Monitoring is granted. An already-active tap is never
//! installed twice.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::activity::event::HidSample;

static TAP_ACTIVE: AtomicBool = AtomicBool::new(false);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// Live CGEventTap mach port, kept so E2E can disable the real tap.
static TAP_PORT: AtomicUsize = AtomicUsize::new(0);
/// E2E holds production retry until the blocked layout has been measured.
static RETRY_HOLD: AtomicBool = AtomicBool::new(false);
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
static FAIL_LOGGED: AtomicBool = AtomicBool::new(false);

/// True when the session CGEventTap is listening.
pub fn tap_active() -> bool {
    TAP_ACTIVE.load(Ordering::SeqCst)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn set_tap_active(active: bool) {
    TAP_ACTIVE.store(active, Ordering::SeqCst);
}

/// Retry only after a grant appears and the tap is still down.
pub fn should_retry_install(active: bool, granted: bool) -> bool {
    !active && granted
}

/// Install the shared session tap (shortcuts + activity HID). No-op in unit tests.
pub fn install() {
    try_install(false);
}

/// Reinstall on the UI/main run loop when the tap is down and Input Monitoring
/// is granted. Safe to call often: no-ops while active or already installing.
pub fn retry_if_needed() {
    if RETRY_HOLD.load(Ordering::SeqCst) {
        return;
    }
    if !should_retry_install(tap_active(), crate::input_monitor::granted()) {
        return;
    }
    try_install(true);
}

/// Keep the tap down until live E2E has measured the blocked banner.
pub fn hold_retry(hold: bool) {
    RETRY_HOLD.store(hold, Ordering::SeqCst);
}

/// Disable the live session tap. `HookHealth` then reads `tap_active() == false`.
/// Production `retry_if_needed` reinstalls when Input Monitoring is granted.
pub fn disable_live_tap() -> bool {
    if cfg!(test) || !tap_active() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        macos::disable_live_tap();
    }
    set_tap_active(false);
    hold_retry(true);
    eprintln!("sherpa: HID tap disabled");
    true
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn remember_tap_port(port: usize) {
    TAP_PORT.store(port, Ordering::SeqCst);
}

fn try_install(retry: bool) {
    if cfg!(test) {
        return;
    }
    if tap_active() {
        return;
    }
    if INSTALLING.swap(true, Ordering::SeqCst) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        macos::install(retry);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = retry;
        set_tap_active(false);
    }
    INSTALLING.store(false, Ordering::SeqCst);
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn note_install_ok() {
    set_tap_active(true);
    FAIL_LOGGED.store(false, Ordering::SeqCst);
    eprintln!("sherpa: HID tap installed");
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn note_install_failed(reason: &str) {
    set_tap_active(false);
    if !FAIL_LOGGED.swap(true, Ordering::SeqCst) {
        eprintln!("{reason}");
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

/// In-process install gate used by unit tests (live tap stays off under cfg(test)).
#[cfg(test)]
#[derive(Debug, Default)]
pub struct InstallGate {
    active: bool,
    installing: bool,
    attempts: u32,
}

#[cfg(test)]
impl InstallGate {
    pub fn begin(&mut self) -> bool {
        if self.active || self.installing {
            return false;
        }
        self.installing = true;
        self.attempts += 1;
        true
    }

    pub fn finish_ok(&mut self) {
        self.installing = false;
        self.active = true;
    }

    pub fn finish_fail(&mut self) {
        self.installing = false;
        self.active = false;
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_install_is_not_a_permanent_dead_end() {
        let mut gate = InstallGate::default();
        assert!(gate.begin());
        gate.finish_fail();
        assert!(!gate.active());
        assert!(gate.begin(), "retry after failure must be allowed");
        gate.finish_ok();
        assert!(gate.active());
        assert_eq!(gate.attempts(), 2);
    }

    #[test]
    fn active_tap_is_not_installed_twice() {
        let mut gate = InstallGate::default();
        assert!(gate.begin());
        gate.finish_ok();
        assert!(!gate.begin());
        assert_eq!(gate.attempts(), 1);
    }

    #[test]
    fn overlapping_install_is_rejected() {
        let mut gate = InstallGate::default();
        assert!(gate.begin());
        assert!(!gate.begin());
        gate.finish_fail();
        assert!(gate.begin());
    }

    #[test]
    fn retry_waits_for_grant_and_stops_once_active() {
        assert!(!should_retry_install(false, false));
        assert!(should_retry_install(false, true));
        assert!(!should_retry_install(true, true));
        assert!(!should_retry_install(true, false));
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::sample_from_key;
    use crate::activity::event::{HidKind, HidSample};
    use crate::activity::macos::secure_input_enabled;
    use crate::activity::wake;
    use crate::hotkeys;
    use core_foundation::base::TCFType;
    use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
    use core_graphics::event::{
        CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
        EventField,
    };
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAST_PTR_MS: AtomicU64 = AtomicU64::new(0);

    pub fn install(retry: bool) {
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
                    crate::hid_tap::remember_tap_port(
                        tap.mach_port.as_concrete_TypeRef() as usize,
                    );
                    std::mem::forget((tap, source));
                    crate::hid_tap::note_install_ok();
                } else {
                    crate::hid_tap::note_install_failed("sherpa: HID tap run-loop source failed");
                }
            }
            Err(_) => {
                let _ = retry;
                crate::hid_tap::note_install_failed("sherpa: HID tap needs Input Monitoring");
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

    pub fn disable_live_tap() {
        let port = super::TAP_PORT.load(Ordering::SeqCst);
        if port == 0 {
            return;
        }
        unsafe {
            CGEventTapEnable(port as core_foundation::mach_port::CFMachPortRef, false);
        }
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventTapEnable(
            tap: core_foundation::mach_port::CFMachPortRef,
            enable: bool,
        );
    }
}
