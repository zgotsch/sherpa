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
//!
//! After a signing-identity change, Settings can still show Sherpa **on** while
//! preflight is **false**. Detect that mismatch (best-effort via TCC.db) and
//! guide a one-time toggle off/on + relaunch instead of re-prompting blindly.

#[cfg(target_os = "macos")]
use core_graphics::access::ScreenCaptureAccess;

/// Bundle id System Settings / TCC use for packaged Sherpa.app.
pub const SHERPA_BUNDLE_ID: &str = "com.zgotsch.sherpa";

/// Whether this process already has Screen Recording access.
///
/// Uses `CGPreflightScreenCaptureAccess` — the correct non-prompting check.
/// A `false` result with System Settings still showing Sherpa enabled almost
/// always means the running binary's codesign DR no longer matches the TCC row
/// (classic ad-hoc rebuild churn or post-identity-switch stale row).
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
/// Prefer calling only when [`screen_permission_state`] is
/// [`ScreenPermissionState::Missing`].
pub fn request_screen_recording() -> bool {
    #[cfg(target_os = "macos")]
    {
        // Skip the system sheet when preflight already says yes (e.g. Recheck).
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

/// Effective Screen Recording UX state for this process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenPermissionState {
    /// `CGPreflightScreenCaptureAccess` is true.
    Granted,
    /// Preflight false and no Settings-on evidence yet — safe to prompt once.
    Missing,
    /// Preflight false while Settings/TCC still shows Sherpa allowed (or we
    /// already prompted once). Guide toggle off/on + relaunch; do not re-prompt.
    SettingsOnPreflightOff,
}

impl ScreenPermissionState {
    pub fn privacy_blocked(self) -> bool {
        !matches!(self, Self::Granted)
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Granted => "",
            Self::Missing => PERMISSION_HINT_MISSING,
            Self::SettingsOnPreflightOff => PERMISSION_HINT_MISMATCH,
        }
    }
}

/// Process-local: we already called [`request_screen_recording`] once.
#[derive(Debug, Default, Clone, Copy)]
pub struct PermissionPromptGate {
    requested: bool,
}

impl PermissionPromptGate {
    pub fn already_requested(self) -> bool {
        self.requested
    }

    pub fn mark_requested(&mut self) {
        self.requested = true;
    }
}

/// Classify Screen Recording for UI / coach. Pure over the three inputs so tests
/// can cover the Settings-on / preflight-off branch without mutating TCC.
pub fn classify_screen_permission(
    preflight: bool,
    settings_grant: Option<bool>,
    already_requested: bool,
) -> ScreenPermissionState {
    if preflight {
        return ScreenPermissionState::Granted;
    }
    // Settings/TCC still shows allowed for our bundle, but this process cannot
    // capture — classic stale csreq after a signing-identity change.
    if settings_grant == Some(true) {
        return ScreenPermissionState::SettingsOnPreflightOff;
    }
    // Blind re-prompts never fix a stale Settings row (and annoy when denied).
    if already_requested {
        return ScreenPermissionState::SettingsOnPreflightOff;
    }
    ScreenPermissionState::Missing
}

/// True when this process is the packaged `Sherpa.app` binary (not `cargo run`).
pub fn running_as_packaged_sherpa() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .is_some_and(|p| p.contains(".app/Contents/MacOS/"))
}

/// Live classification using preflight + best-effort Settings grant probe.
///
/// The TCC Settings probe is only consulted for packaged `Sherpa.app`. A
/// `cargo run` binary inherits the terminal/IDE TCC identity, so comparing it
/// to the `com.zgotsch.sherpa` Settings row would false-positive as mismatch.
pub fn screen_permission_state(gate: &PermissionPromptGate) -> ScreenPermissionState {
    let settings = if running_as_packaged_sherpa() {
        settings_appears_granted_for_sherpa()
    } else {
        None
    };
    classify_screen_permission(
        screen_recording_granted(),
        settings,
        gate.already_requested(),
    )
}

/// Prompt at most once when state is [`ScreenPermissionState::Missing`], then
/// reclassify. Never prompts for the mismatch / post-prompt repair path.
pub fn ensure_screen_permission(gate: &mut PermissionPromptGate) -> ScreenPermissionState {
    let state = screen_permission_state(gate);
    if state != ScreenPermissionState::Missing {
        return state;
    }
    gate.mark_requested();
    let _ = request_screen_recording();
    screen_permission_state(gate)
}

/// Best-effort: does System Settings / TCC still show Screen Recording allowed
/// for packaged Sherpa? `None` if TCC.db is unreadable (common without FDA).
pub fn settings_appears_granted_for_sherpa() -> Option<bool> {
    settings_appears_granted_for_bundle(SHERPA_BUNDLE_ID)
}

fn settings_appears_granted_for_bundle(bundle_id: &str) -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        probe_tcc_screen_capture_allowed(bundle_id)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bundle_id;
        None
    }
}

/// macOS stores Screen Recording in the **system** TCC database (user DB often
/// has no `kTCCServiceScreenCapture` rows). Reading may fail without Full Disk
/// Access — callers must treat `None` as unknown, not denied.
#[cfg(target_os = "macos")]
fn probe_tcc_screen_capture_allowed(bundle_id: &str) -> Option<bool> {
    let paths = [
        "/Library/Application Support/com.apple.TCC/TCC.db",
        &format!(
            "{}/Library/Application Support/com.apple.TCC/TCC.db",
            std::env::var("HOME").unwrap_or_default()
        ),
    ];

    let mut saw_readable = false;
    let mut allowed = false;
    for path in paths {
        match query_tcc_screen_capture_auth(path, bundle_id) {
            Some(true) => {
                saw_readable = true;
                allowed = true;
            }
            Some(false) => {
                saw_readable = true;
            }
            None => {}
        }
    }
    if !saw_readable {
        return None;
    }
    Some(allowed)
}

/// `auth_value == 2` is allowed on modern TCC. Returns `None` if the DB cannot
/// be opened/queried; `Some(false)` if readable but no allowed row for client.
#[cfg(target_os = "macos")]
fn query_tcc_screen_capture_auth(db_path: &str, bundle_id: &str) -> Option<bool> {
    if !std::path::Path::new(db_path).is_file() {
        return None;
    }
    // Keep the query tiny and read-only; never write TCC.db.
    let output = std::process::Command::new("sqlite3")
        .args([
            db_path,
            &format!(
                "SELECT auth_value FROM access WHERE service='kTCCServiceScreenCapture' \
                 AND client='{bundle_id}' LIMIT 8;"
            ),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Empty successful read ⇒ no row for this client in this DB.
    let mut found_allowed = false;
    let mut found_any = false;
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        found_any = true;
        if line == "2" {
            found_allowed = true;
        }
    }
    if found_allowed {
        return Some(true);
    }
    // Readable DB: either no row, or only non-allowed auth_value(s).
    let _ = found_any;
    Some(false)
}

/// First-time / clearly-off copy — still mentions the mismatch escape hatch.
pub const PERMISSION_HINT_MISSING: &str = "Screen Recording is off for this process. \
Enable it in System Settings → Privacy & Security → Screen Recording \
(for Sherpa.app — use mise run app so signing stays stable), then Recheck. \
If Settings already shows Sherpa on, use the toggle off/on + relaunch steps.";

/// Settings-on / preflight-off guided repair (one-time after identity change).
pub const PERMISSION_HINT_MISMATCH: &str = "Screen Recording looks granted in System Settings, \
but this Sherpa process still can't capture (stale TCC row after a signing change). \
1) Open Screen Recording settings. 2) Toggle Sherpa OFF, then ON. \
3) Fully quit Sherpa and relaunch (mise run app). 4) Tap Recheck — \
do not keep dismissing the system prompt.";

/// Multi-line diagnose dump for `--diagnose-screen-permission`.
pub fn diagnose_screen_permission_report(gate: &PermissionPromptGate) -> String {
    let preflight = screen_recording_granted();
    let packaged = running_as_packaged_sherpa();
    let settings_raw = settings_appears_granted_for_sherpa();
    let settings = if packaged { settings_raw } else { None };
    let state = classify_screen_permission(preflight, settings, gate.already_requested());
    let settings_s = match settings {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    };
    let settings_raw_s = match settings_raw {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    };
    let state_s = match state {
        ScreenPermissionState::Granted => "granted",
        ScreenPermissionState::Missing => "missing",
        ScreenPermissionState::SettingsOnPreflightOff => "settings_on_preflight_off",
    };
    // Non-mutating check: if preflight flipped false with the same Settings probe,
    // would we enter the guided toggle path? (verification aid — does not change TCC)
    let would_mismatch = classify_screen_permission(false, settings, false);
    let would_mismatch_s = match would_mismatch {
        ScreenPermissionState::Granted => "granted",
        ScreenPermissionState::Missing => "missing",
        ScreenPermissionState::SettingsOnPreflightOff => "settings_on_preflight_off",
    };
    format!(
        "preflight={}\npackaged_app={}\nsettings_grant={}\nsettings_grant_raw={}\nalready_requested={}\nstate={}\nif_preflight_false={}\nbundle_id={}\n",
        if preflight { "true" } else { "false" },
        if packaged { "true" } else { "false" },
        settings_s,
        settings_raw_s,
        if gate.already_requested() {
            "true"
        } else {
            "false"
        },
        state_s,
        would_mismatch_s,
        SHERPA_BUNDLE_ID,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_granted_wins() {
        assert_eq!(
            classify_screen_permission(true, Some(true), true),
            ScreenPermissionState::Granted
        );
        assert_eq!(
            classify_screen_permission(true, None, false),
            ScreenPermissionState::Granted
        );
    }

    #[test]
    fn classify_settings_on_preflight_off() {
        assert_eq!(
            classify_screen_permission(false, Some(true), false),
            ScreenPermissionState::SettingsOnPreflightOff
        );
    }

    #[test]
    fn classify_missing_before_prompt() {
        assert_eq!(
            classify_screen_permission(false, Some(false), false),
            ScreenPermissionState::Missing
        );
        assert_eq!(
            classify_screen_permission(false, None, false),
            ScreenPermissionState::Missing
        );
    }

    #[test]
    fn classify_stops_reprompting_after_one_request() {
        assert_eq!(
            classify_screen_permission(false, None, true),
            ScreenPermissionState::SettingsOnPreflightOff
        );
        assert_eq!(
            classify_screen_permission(false, Some(false), true),
            ScreenPermissionState::SettingsOnPreflightOff
        );
    }

    #[test]
    fn mismatch_hint_walks_through_toggle_and_relaunch() {
        let hint = ScreenPermissionState::SettingsOnPreflightOff.hint();
        assert!(hint.contains("Toggle Sherpa OFF"));
        assert!(hint.contains("relaunch"));
        assert!(hint.contains("Recheck"));
        assert!(!hint.is_empty());
    }
}
