//! Screen Recording (TCC) helpers.
//!
//! Running via `cargo run` attaches TCC to the launching terminal/IDE, not a
//! Sherpa bundle id. A packaged `.app` (see `macos/Info.plist`) gets its own
//! entry, keyed by the codesign **designated requirement**.
//!
//! `mise run app` signs with the stable local identity `Sherpa Local` so the DR
//! stays `identifier "com.zgotsch.sherpa" and certificate leaf = H"…"`. Ad-hoc
//! signing (`codesign --sign -`) pins DR to the binary cdhash and makes
//! `CGPreflightScreenCaptureAccess` false-negative after every rebuild even when
//! System Settings still shows an old Sherpa grant.

#[cfg(target_os = "macos")]
use core_graphics::access::ScreenCaptureAccess;

/// Whether this process already has Screen Recording access.
///
/// Uses `CGPreflightScreenCaptureAccess` — the correct non-prompting check.
/// A `false` result with System Settings still showing Sherpa enabled almost
/// always means the running binary's codesign DR no longer matches the TCC row
/// (classic ad-hoc rebuild churn).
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
///
/// Prefer calling only when [`screen_recording_granted`] is false.
pub fn request_screen_recording() -> bool {
    #[cfg(target_os = "macos")]
    {
        // Skip the system sheet when preflight already says yes (e.g. Retry chip).
        if ScreenCaptureAccess.preflight() {
            return true;
        }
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
(for Sherpa.app — use mise run app so signing stays stable), \
then click Retry. If Settings already shows Sherpa on, toggle it off/on once \
after a signing-identity change, then relaunch.";
