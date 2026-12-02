//! Allowlisted, window-scoped capture.
//!
//! Privacy invariant: never capture the full desktop by default. Only the frontmost
//! allowlisted coding app (VS Code, Zed, Cursor/Grok) may be snapshotted, and only
//! when the companion is not paused.

pub mod allowlist;
pub mod backend;
pub mod frontmost;
pub mod permission;

#[cfg(target_os = "macos")]
pub mod macos_cg;
#[cfg(target_os = "macos")]
pub mod macos_sck;

pub use allowlist::{allowlist_labels, is_allowed, AllowedApp};
pub use backend::{CaptureBackend, CaptureError, CaptureFrame, PlatformCaptureBackend};
pub use permission::{
    PERMISSION_HINT_MISMATCH, PERMISSION_HINT_MISSING, PermissionPromptGate, ScreenPermissionState,
    diagnose_exit_code, diagnose_screen_permission_report, ensure_screen_permission,
    open_screen_recording_settings, request_screen_recording, running_as_packaged_sherpa,
    screen_permission_state, screen_recording_granted, settings_appears_granted_for_sherpa,
};
