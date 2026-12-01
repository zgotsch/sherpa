//! Capture backend trait + macOS platform backend (SCK preferred, CG fallback).

use thiserror::Error;

use crate::attention::ScreenRect;

use super::allowlist::AllowedApp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmostApp {
    pub bundle_id: String,
    pub name: String,
    pub window_title: Option<String>,
    pub pid: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct CaptureFrame {
    pub app: AllowedApp,
    pub window_title: Option<String>,
    pub image_bytes: Vec<u8>,
    pub mime: &'static str,
    /// Captured window bounds in global desktop points (top-left origin), when known.
    /// Used to map [`crate::attention::AttentionRegion`] onto the screen overlay.
    pub window_bounds: Option<ScreenRect>,
}

impl CaptureFrame {
    pub fn data_url(&self) -> String {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&self.image_bytes);
        format!("data:{};base64,{b64}", self.mime)
    }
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

#[cfg(target_os = "macos")]
pub type PlatformCaptureBackend = super::macos_cg::MacCaptureBackend;

#[cfg(not(target_os = "macos"))]
#[derive(Debug, Default)]
pub struct PlatformCaptureBackend {
    pub muted: bool,
    pub paused: bool,
}

#[cfg(target_os = "macos")]
impl CaptureBackend for super::macos_cg::MacCaptureBackend {
    fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError> {
        self.probe_frontmost()
    }

    fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError> {
        self.capture_frame()
    }
}

#[cfg(not(target_os = "macos"))]
impl CaptureBackend for PlatformCaptureBackend {
    fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError> {
        Ok(None)
    }

    fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError> {
        if self.muted || self.paused {
            return Err(CaptureError::Halted);
        }
        Err(CaptureError::Unavailable(
            "capture is only implemented on macOS".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halt_flags_short_circuit() {
        #[cfg(target_os = "macos")]
        let backend = PlatformCaptureBackend::with_halt_flags(false, true);
        #[cfg(not(target_os = "macos"))]
        let backend = PlatformCaptureBackend {
            paused: true,
            muted: false,
        };
        assert!(matches!(
            CaptureBackend::capture_allowlisted_frontmost(&backend),
            Err(CaptureError::Halted)
        ));
    }
}
