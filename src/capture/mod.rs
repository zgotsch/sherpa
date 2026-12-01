//! Allowlisted, window-scoped capture.
//!
//! Privacy invariant: never capture the full desktop by default. Only the frontmost
//! allowlisted coding app (VS Code, Zed, Cursor/Grok) may be snapshotted, and only
//! when the companion is not muted/paused.

pub mod allowlist;
pub mod backend;
pub mod frontmost;
pub mod permission;

#[cfg(target_os = "macos")]
pub mod macos_cg;
#[cfg(target_os = "macos")]
pub mod macos_sck;

pub use allowlist::{allowlist_labels, is_allowed, AllowedApp};
pub use backend::{CaptureBackend, CaptureError, PlatformCaptureBackend};
pub use permission::{
    PERMISSION_HINT, open_screen_recording_settings, request_screen_recording,
    screen_recording_granted,
};
