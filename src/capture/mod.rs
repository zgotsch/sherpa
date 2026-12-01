//! Allowlisted, window-scoped capture stubs.
//!
//! Privacy invariant: never capture the full desktop by default. Only the frontmost
//! allowlisted coding app (VS Code, Zed, Cursor/Grok) may be snapshotted, and only
//! when the companion is not muted/paused.

#![allow(dead_code)] // scaffold API surface for phases 2+

pub mod allowlist;
pub mod backend;

pub use allowlist::{AllowedApp, default_allowlist};
pub use backend::{CaptureBackend, StubCaptureBackend};
