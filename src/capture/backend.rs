//! Capture backend trait + stub. Real macOS path will use ScreenCaptureKit
//! (window-scoped SCContentFilter) or CGWindowList as a fallback — never full desktop.

use thiserror::Error;

use super::allowlist::{AllowedApp, is_allowed};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmostApp {
    pub bundle_id: String,
    pub name: String,
    pub window_title: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CaptureFrame {
    pub app: AllowedApp,
    pub window_title: Option<String>,
    /// PNG or JPEG bytes once a real backend exists. Stub returns empty.
    pub image_bytes: Vec<u8>,
    pub mime: &'static str,
}

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("screen recording permission missing")]
    PermissionDenied,
    #[error("frontmost app is outside the allowlist")]
    NotAllowlisted,
    #[error("capture paused or muted")]
    Halted,
    #[error("backend unavailable: {0}")]
    Unavailable(String),
}

/// Window-scoped capture. Implementations must refuse non-allowlisted apps.
pub trait CaptureBackend {
    fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError>;

    /// Capture only when the frontmost app is allowlisted. Returns `Ok(None)` when
    /// there is no frontmost window, not when the app is disallowed (`NotAllowlisted`).
    fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError>;
}

/// Compile-time stand-in used by the scaffold. No ScreenCaptureKit calls yet.
#[derive(Debug, Default)]
pub struct StubCaptureBackend {
    pub paused: bool,
    pub muted: bool,
}

impl CaptureBackend for StubCaptureBackend {
    fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError> {
        // Phase 2: NSWorkspace.frontmostApplication + optional Accessibility title.
        Ok(None)
    }

    fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError> {
        if self.muted || self.paused {
            return Err(CaptureError::Halted);
        }
        let Some(front) = self.frontmost_app()? else {
            return Ok(None);
        };
        let Some(app) = is_allowed(&front.bundle_id) else {
            return Err(CaptureError::NotAllowlisted);
        };
        // Phase 2: ScreenCaptureKit window filter for `app` only — no full-desktop capture.
        let _ = app;
        Err(CaptureError::Unavailable(
            "ScreenCaptureKit backend not wired in scaffold".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_is_idle_without_frontmost() {
        let backend = StubCaptureBackend::default();
        assert!(matches!(backend.frontmost_app(), Ok(None)));
        assert!(matches!(backend.capture_allowlisted_frontmost(), Ok(None)));
    }

    #[test]
    fn halt_flags_short_circuit() {
        let backend = StubCaptureBackend {
            paused: true,
            muted: false,
        };
        assert!(matches!(
            backend.capture_allowlisted_frontmost(),
            Err(CaptureError::Halted)
        ));
    }
}
