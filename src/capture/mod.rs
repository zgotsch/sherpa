//! Allowlisted, window-scoped capture.
//!
//! Privacy invariant: never capture the full desktop by default. Only the frontmost
//! allowlisted coding app (VS Code, Zed, Cursor/Grok) may be snapshotted, and only
//! when the companion is not muted/paused.

pub mod allowlist;
pub mod backend;
pub mod frontmost;

#[cfg(target_os = "macos")]
pub mod macos_cg;

pub use allowlist::{allowlist_labels, is_allowed};
pub use backend::{CaptureBackend, CaptureError, PlatformCaptureBackend};
