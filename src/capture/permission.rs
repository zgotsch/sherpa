//! Screen Recording (TCC) helpers.
//!
//! Running via `cargo run` attaches TCC to the launching terminal/IDE, not a
//! Sherpa bundle id. A packaged `.app` (see `macos/Info.plist`) gets its own entry.

#[cfg(target_os = "macos")]
use core_graphics::access::ScreenCaptureAccess;

/// Whether this process already has Screen Recording access.
pub fn screen_recording_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        ScreenCaptureAccess.preflight()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Ask macOS for Screen Recording access. May show the system prompt once.
/// Returns whether access is granted after the call.
pub fn request_screen_recording() -> bool {
    #[cfg(target_os = "macos")]
    {
        ScreenCaptureAccess.request()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Open System Settings to the Screen Recording privacy pane (best-effort).
pub fn open_screen_recording_settings() {
    #[cfg(target_os = "macos")]
    {
        // Sequoia / recent Settings URL first; classic pane as fallback.
        let urls = [
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        ];
        for url in urls {
            let ok = std::process::Command::new("open")
                .arg(url)
                .spawn()
                .map(|mut child| child.wait().map(|status| status.success()).unwrap_or(false))
                .unwrap_or(false);
            if ok {
                return;
            }
        }
    }
}

pub const PERMISSION_HINT: &str = "Screen Recording is off for this process. \
Enable it in System Settings → Privacy & Security → Screen Recording \
(for the Terminal/IDE that launched Sherpa, or for Sherpa.app once bundled), \
then click Retry.";
