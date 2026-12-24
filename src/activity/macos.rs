//! Live macOS wake sources: NSWorkspace focus + non-activating AXObserver.
//!
//! Never calls `activate_editor`. Background observation must not steal focus.
//! Skipped entirely under `cfg(test)` and `SHERPA_TEST_MODE`.

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use core_foundation::base::{CFTypeRef, TCFType};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use core_foundation::string::CFString;

use super::event::{ActivityEvent, AxHint, Wake};
use super::wake;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static WATCH_PID: AtomicI32 = AtomicI32::new(0);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXObserverCreate(application: i32, callback: AXObserverCallback, out: *mut CFTypeRef)
    -> i32;
    fn AXObserverAddNotification(
        observer: CFTypeRef,
        element: CFTypeRef,
        notification: CFTypeRef,
        refcon: *mut c_void,
    ) -> i32;
    fn AXObserverGetRunLoopSource(observer: CFTypeRef) -> CFTypeRef;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

type AXObserverCallback = extern "C" fn(CFTypeRef, CFTypeRef, CFTypeRef, *mut c_void);

pub fn secure_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

pub fn install_live() {
    if cfg!(test) || crate::test_mode::enabled() {
        return;
    }
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("sherpa-activity-ax".into())
        .spawn(run_ax_loop)
        .ok();
    install_workspace_observer();
}

/// Point the AXObserver at an allowlisted editor pid. Does not activate the app.
/// Notifies only when the watched pid changes, so the decide loop cannot self-wake.
pub fn watch_pid(pid: i32) -> bool {
    let prev = WATCH_PID.swap(pid, Ordering::Relaxed);
    if prev == pid {
        return false;
    }
    wake::notify(Wake::Ax);
    true
}

#[cfg(test)]
pub fn watched_pid() -> i32 {
    WATCH_PID.load(Ordering::Relaxed)
}

#[cfg(test)]
pub fn reset_watched_pid() {
    WATCH_PID.store(0, Ordering::Relaxed);
}

fn install_workspace_observer() {
    // NSWorkspace activation is observed on the AppKit main thread via a
    // lightweight poll-free notification: we register on a helper thread that
    // owns a CFRunLoop and listens for workspace activation distributed notes.
    std::thread::Builder::new()
        .name("sherpa-activity-focus".into())
        .spawn(|| {
            use objc2_app_kit::NSWorkspace;
            use objc2_foundation::NSString;
            let workspace = NSWorkspace::sharedWorkspace();
            let center = workspace.notificationCenter();
            let name = NSString::from_str("NSWorkspaceDidActivateApplicationNotification");
            // Block observer: wake the decide loop; it re-reads the focused app.
            let block = block2::RcBlock::new(move |_note: *mut objc2::runtime::AnyObject| {
                wake::notify(Wake::Focus);
            });
            unsafe {
                let _: *mut objc2::runtime::AnyObject = objc2::msg_send![
                    &*center,
                    addObserverForName: &*name,
                    object: ptr::null::<objc2::runtime::AnyObject>(),
                    queue: ptr::null::<objc2::runtime::AnyObject>(),
                    usingBlock: &*block
                ];
            }
            std::mem::forget(block);
            CFRunLoop::run_current();
        })
        .ok();
}

fn run_ax_loop() {
    let mut attached_pid = 0;
    let mut observer: CFTypeRef = ptr::null();
    loop {
        let pid = WATCH_PID.load(Ordering::Relaxed);
        if pid > 0 && pid != attached_pid {
            if !observer.is_null() {
                unsafe { core_foundation::base::CFRelease(observer) };
            }
            observer = attach_observer(pid);
            attached_pid = pid;
            emit_ax_snapshot(pid);
        }
        unsafe {
            CFRunLoop::run_in_mode(
                kCFRunLoopDefaultMode,
                std::time::Duration::from_millis(250),
                false,
            );
        }
    }
}

fn attach_observer(pid: i32) -> CFTypeRef {
    let mut observer: CFTypeRef = ptr::null_mut();
    let err = unsafe { AXObserverCreate(pid, ax_callback, &mut observer) };
    if err != 0 || observer.is_null() {
        return ptr::null();
    }
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if app.is_null() {
        return observer;
    }
    for name in [
        "AXFocusedWindowChanged",
        "AXTitleChanged",
        "AXFocusedUIElementChanged",
    ] {
        let n = CFString::new(name);
        unsafe {
            let _ = AXObserverAddNotification(
                observer,
                app,
                n.as_concrete_TypeRef() as CFTypeRef,
                ptr::null_mut(),
            );
        }
    }
    unsafe { core_foundation::base::CFRelease(app) };
    let source = unsafe { AXObserverGetRunLoopSource(observer) };
    if !source.is_null() {
        CFRunLoop::get_current().add_source(
            unsafe { &*(source as *const core_foundation::runloop::CFRunLoopSource) },
            unsafe { kCFRunLoopCommonModes },
        );
    }
    observer
}

extern "C" fn ax_callback(
    _observer: CFTypeRef,
    _element: CFTypeRef,
    _notification: CFTypeRef,
    _refcon: *mut c_void,
) {
    let pid = WATCH_PID.load(Ordering::Relaxed);
    if pid > 0 {
        emit_ax_snapshot(pid);
    } else {
        wake::notify(Wake::Ax);
    }
}

/// Read the editor title through AX without activating the app.
pub fn observe_title_without_activate(pid: i32) -> Option<String> {
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if app.is_null() {
        return None;
    }
    let title = copy_title(app);
    unsafe { core_foundation::base::CFRelease(app) };
    title
}

fn emit_ax_snapshot(pid: i32) {
    let title = observe_title_without_activate(pid);
    let error_hint = title
        .as_deref()
        .is_some_and(super::engine::title_looks_like_error);
    wake::push_live(
        ActivityEvent::Ax(AxHint {
            pid,
            title,
            error_hint,
        }),
        Wake::Ax,
    );
}

fn copy_title(app: CFTypeRef) -> Option<String> {
    let window = copy_attr(app, "AXFocusedWindow").or_else(|| copy_attr(app, "AXMainWindow"))?;
    let title = copy_attr_string(window, "AXTitle");
    unsafe { core_foundation::base::CFRelease(window) };
    title
}

fn copy_attr(element: CFTypeRef, name: &str) -> Option<CFTypeRef> {
    let attr = CFString::new(name);
    let mut value: CFTypeRef = ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValue(element, attr.as_concrete_TypeRef() as CFTypeRef, &mut value)
    };
    if err != 0 || value.is_null() {
        None
    } else {
        Some(value)
    }
}

fn copy_attr_string(element: CFTypeRef, name: &str) -> Option<String> {
    let value = copy_attr(element, name)?;
    let s = unsafe { CFString::wrap_under_create_rule(value as _) }.to_string();
    if s.is_empty() { None } else { Some(s) }
}
