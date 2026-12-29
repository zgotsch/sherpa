//! Live macOS wake sources: NSWorkspace focus + non-activating AXObserver.
//!
//! Never calls `activate_editor`. Background observation must not steal focus.
//! Skipped under `cfg(test)` so unit tests stay in-process. `SHERPA_TEST_MODE`
//! is isolation only (tray / Keychain / SQLite / sidecar) and does **not** skip
//! these live hooks.

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use core_foundation::base::{CFGetTypeID, CFTypeRef, TCFType};
use core_foundation::runloop::{
    CFRunLoop, CFRunLoopSource, CFRunLoopSourceRef, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use core_foundation::string::CFString;

use super::event::{ActivityEvent, AxHint, Wake};
use super::wake;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static WATCH_PID: AtomicI32 = AtomicI32::new(0);
static OBSERVER_ATTACHED: AtomicBool = AtomicBool::new(false);
static AX_RETRY: AtomicBool = AtomicBool::new(false);
static AX_FAIL_LOGGED: AtomicBool = AtomicBool::new(false);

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
    fn AXObserverGetRunLoopSource(observer: CFTypeRef) -> CFRunLoopSourceRef;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

type AXObserverCallback = extern "C" fn(CFTypeRef, CFTypeRef, CFTypeRef, *mut c_void);

pub fn secure_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

pub fn live_installed() -> bool {
    INSTALLED.load(Ordering::SeqCst)
}

pub fn install_live() {
    if cfg!(test) {
        return;
    }
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    eprintln!("sherpa: install_live starting (AXObserver + NSWorkspace focus)");
    std::thread::Builder::new()
        .name("sherpa-activity-ax".into())
        .spawn(run_ax_loop)
        .ok();
    eprintln!("sherpa: thread sherpa-activity-ax started");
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

pub fn watched_pid() -> i32 {
    WATCH_PID.load(Ordering::Relaxed)
}

pub fn observer_attached() -> bool {
    OBSERVER_ATTACHED.load(Ordering::SeqCst)
}

/// Ask the AX loop to reattach after Accessibility becomes trusted.
pub fn request_ax_retry() {
    AX_RETRY.store(true, Ordering::SeqCst);
    wake::notify(Wake::Ax);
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
            eprintln!("sherpa: thread sherpa-activity-focus observing NSWorkspace");
            CFRunLoop::run_current();
        })
        .ok();
    eprintln!("sherpa: thread sherpa-activity-focus started");
}

fn run_ax_loop() {
    let mut attached_pid = 0;
    let mut observer: CFTypeRef = ptr::null();
    loop {
        let pid = WATCH_PID.load(Ordering::Relaxed);
        let retry = AX_RETRY.swap(false, Ordering::SeqCst);
        if pid > 0 && pid != attached_pid {
            detach_observer(observer);
            observer = attach_observer(pid);
            attached_pid = pid;
            note_ax_attach(pid, observer);
            emit_ax_snapshot(pid);
        } else if pid > 0 && observer.is_null() && retry {
            // Previous attach failed (Accessibility off). Retry after a grant
            // without treating the pid as a permanent dead-end.
            observer = attach_observer(pid);
            attached_pid = pid;
            note_ax_attach(pid, observer);
            if !observer.is_null() {
                emit_ax_snapshot(pid);
            }
        } else if pid <= 0 && attached_pid != 0 {
            detach_observer(observer);
            observer = ptr::null();
            OBSERVER_ATTACHED.store(false, Ordering::SeqCst);
            eprintln!("sherpa: AX detach pid={attached_pid}");
            attached_pid = 0;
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

fn note_ax_attach(pid: i32, observer: CFTypeRef) {
    if observer.is_null() {
        OBSERVER_ATTACHED.store(false, Ordering::SeqCst);
        if !AX_FAIL_LOGGED.swap(true, Ordering::SeqCst) {
            eprintln!("sherpa: AX attach pid={pid} observer=none");
        }
    } else {
        OBSERVER_ATTACHED.store(true, Ordering::SeqCst);
        AX_FAIL_LOGGED.store(false, Ordering::SeqCst);
        eprintln!("sherpa: AX attach pid={pid} observer=ok");
    }
}

fn attach_observer(pid: i32) -> CFTypeRef {
    let mut observer: CFTypeRef = ptr::null_mut();
    let err = unsafe { AXObserverCreate(pid, ax_callback, &mut observer) };
    if err != 0 || observer.is_null() {
        return ptr::null();
    }
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if !app.is_null() {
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
    }
    add_observer_run_loop_source(observer);
    observer
}

/// `AXObserverGetRunLoopSource` follows the CF Get rule: wrap, do not cast the
/// raw ref to `*const CFRunLoopSource` (that reads the object's isa pointer).
fn wrap_run_loop_source_get_rule(source: CFRunLoopSourceRef) -> Option<CFRunLoopSource> {
    if source.is_null() {
        None
    } else {
        Some(unsafe { CFRunLoopSource::wrap_under_get_rule(source) })
    }
}

fn add_observer_run_loop_source(observer: CFTypeRef) {
    let source_ref = unsafe { AXObserverGetRunLoopSource(observer) };
    if let Some(source) = wrap_run_loop_source_get_rule(source_ref) {
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    }
}

fn remove_observer_run_loop_source(observer: CFTypeRef) {
    let source_ref = unsafe { AXObserverGetRunLoopSource(observer) };
    if let Some(source) = wrap_run_loop_source_get_rule(source_ref) {
        CFRunLoop::get_current().remove_source(&source, unsafe { kCFRunLoopCommonModes });
    }
}

fn detach_observer(observer: CFTypeRef) {
    if observer.is_null() {
        return;
    }
    remove_observer_run_loop_source(observer);
    unsafe { core_foundation::base::CFRelease(observer) };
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
    if unsafe { CFGetTypeID(value) } != CFString::type_id() {
        unsafe { core_foundation::base::CFRelease(value) };
        return None;
    }
    let s = unsafe { CFString::wrap_under_create_rule(value as _) }.to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_foundation::base::CFRelease;
    use core_foundation::runloop::{CFRunLoopSourceContext, CFRunLoopSourceCreate};

    extern "C" fn nop_perform(_info: *const c_void) {}

    fn add_get_rule_source(source_ref: CFRunLoopSourceRef) -> CFRunLoopSource {
        let source = wrap_run_loop_source_get_rule(source_ref)
            .unwrap_or_else(|| panic!("CFRunLoopSource Get-rule wrap"));
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        source
    }

    #[test]
    fn wrap_under_get_rule_add_source_uses_real_cf_object() {
        // Same wrap + add_source path as attach_observer. Casting the raw ref to
        // *const CFRunLoopSource and dereferencing SIGBUSes on ARM64 here.
        let mut context = CFRunLoopSourceContext {
            version: 0,
            info: ptr::null_mut(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: nop_perform,
        };
        // NULL allocator selects the default CF allocator.
        let source_ref = unsafe { CFRunLoopSourceCreate(ptr::null(), 0, &mut context) };
        assert!(!source_ref.is_null(), "CFRunLoopSourceCreate");
        assert_eq!(
            unsafe { CFGetTypeID(source_ref as CFTypeRef) },
            CFRunLoopSource::type_id()
        );

        let source = add_get_rule_source(source_ref);
        let run_loop = CFRunLoop::get_current();
        let mode = unsafe { kCFRunLoopCommonModes };
        assert!(run_loop.contains_source(&source, mode));
        run_loop.remove_source(&source, mode);
        assert!(!run_loop.contains_source(&source, mode));
        drop(source);
        unsafe { CFRelease(source_ref as CFTypeRef) };
    }

    #[test]
    fn attach_observer_own_pid_registers_and_detaches_run_loop_source() {
        let pid = std::process::id() as i32;
        let observer = attach_observer(pid);
        if observer.is_null() {
            // Headless CI may deny AX for this process; the Get-rule wrap test
            // still exercises add_source with a real CFRunLoopSource.
            return;
        }
        let source_ref = unsafe { AXObserverGetRunLoopSource(observer) };
        assert!(
            !source_ref.is_null(),
            "AXObserverGetRunLoopSource for pid {pid}"
        );
        let source = wrap_run_loop_source_get_rule(source_ref)
            .unwrap_or_else(|| panic!("wrap AX observer source"));
        let run_loop = CFRunLoop::get_current();
        let mode = unsafe { kCFRunLoopCommonModes };
        assert!(
            run_loop.contains_source(&source, mode),
            "attach_observer must add the AX source with a Get-rule wrap"
        );
        detach_observer(observer);
        assert!(
            !run_loop.contains_source(&source, mode),
            "detach must remove the AX source before CFRelease"
        );
    }
}
