//! Required OS hook health: Input Monitoring HID tap, Accessibility observer,
//! and Screen Recording. Portrait banner priority is deterministic so the
//! companion stays compact when more than one grant is missing.

use crate::capture::{self, ScreenPermissionState};

/// Snapshot of the OS hooks Sherpa needs while watching an editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookHealth {
    pub screen: ScreenPermissionState,
    pub input_monitoring_granted: bool,
    pub hid_tap_active: bool,
    pub accessibility_trusted: bool,
    pub ax_observer_attached: bool,
    pub watched_pid: i32,
}

impl HookHealth {
    /// Healthy fixture for unit tests and `--scene` stills.
    #[cfg(test)]
    pub fn ok() -> Self {
        Self {
            screen: ScreenPermissionState::Granted,
            input_monitoring_granted: true,
            hid_tap_active: true,
            accessibility_trusted: true,
            ax_observer_attached: true,
            watched_pid: 1,
        }
    }

    /// Live probes from this process. Unit tests skip live taps, so
    /// `hid_tap_active` stays false under `cfg(test)`.
    pub fn live() -> Self {
        let screen = live_screen_state();
        Self {
            screen,
            input_monitoring_granted: crate::input_monitor::granted(),
            hid_tap_active: crate::hid_tap::tap_active(),
            accessibility_trusted: live_ax_trusted(),
            ax_observer_attached: crate::activity::observer_attached(),
            watched_pid: crate::activity::watched_editor_pid(),
        }
    }

    pub fn screen_blocked(self) -> bool {
        self.screen.privacy_blocked()
    }

    /// HID tap is required for typing samples and global shortcuts.
    pub fn hid_dead(self) -> bool {
        !self.hid_tap_active
    }

    /// Accessibility is required for Show line and the live AXObserver.
    pub fn ax_dead(self) -> bool {
        if !self.accessibility_trusted {
            return true;
        }
        self.watched_pid > 0 && !self.ax_observer_attached
    }

    pub fn hid_mismatch(self) -> bool {
        self.input_monitoring_granted && !self.hid_tap_active
    }

    pub fn ax_mismatch(self) -> bool {
        self.accessibility_trusted && self.watched_pid > 0 && !self.ax_observer_attached
    }

    /// Debug drawer labels for a stuck `incoming_events` count.
    pub fn debug_gates(self) -> Vec<&'static str> {
        let mut gates = Vec::new();
        if self.hid_dead() {
            gates.push("hid_tap_off");
        }
        if self.ax_dead() {
            gates.push("ax_off");
        }
        gates
    }

    /// Compact portrait banner. Screen Recording outranks Input Monitoring and
    /// Accessibility; both of those missing combine.
    pub fn portrait_banner(self) -> Option<HookBanner> {
        if self.screen_blocked() {
            return Some(match self.screen {
                ScreenPermissionState::SettingsOnPreflightOff => HookBanner::screen_mismatch(),
                _ => HookBanner::screen_missing(),
            });
        }
        self.im_ax_banner()
    }

    /// Input Monitoring / Accessibility banner after Screen Recording is granted.
    pub fn im_ax_banner(self) -> Option<HookBanner> {
        match (self.hid_dead(), self.ax_dead()) {
            (true, true) => Some(HookBanner::combined(
                self.hid_mismatch(),
                self.ax_mismatch(),
            )),
            (true, false) => Some(if self.hid_mismatch() {
                HookBanner::input_mismatch()
            } else {
                HookBanner::input_missing()
            }),
            (false, true) => Some(if self.ax_mismatch() {
                HookBanner::accessibility_mismatch()
            } else {
                HookBanner::accessibility_missing()
            }),
            (false, false) => None,
        }
    }
}

/// One portrait banner: blocking-error copy plus a single fix action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookBanner {
    pub kind: BannerKind,
    pub hint: &'static str,
    pub action: BannerAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    ScreenMissing,
    ScreenMismatch,
    InputMissing,
    InputMismatch,
    AccessibilityMissing,
    AccessibilityMismatch,
    Combined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerAction {
    ScreenRecording,
    InputMonitoring,
    Accessibility,
    AppsAccess,
}

impl BannerAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::AppsAccess => "Open Apps & Access",
            Self::ScreenRecording | Self::InputMonitoring | Self::Accessibility => {
                "Open System Settings"
            }
        }
    }
}

impl BannerKind {
    pub fn wire(self) -> &'static str {
        match self {
            Self::ScreenMissing => "screen_missing",
            Self::ScreenMismatch => "screen_mismatch",
            Self::InputMissing => "input_missing",
            Self::InputMismatch => "input_mismatch",
            Self::AccessibilityMissing => "accessibility_missing",
            Self::AccessibilityMismatch => "accessibility_mismatch",
            Self::Combined => "combined",
        }
    }
}

impl HookBanner {
    pub fn screen_missing() -> Self {
        Self {
            kind: BannerKind::ScreenMissing,
            hint: capture::PERMISSION_HINT_MISSING,
            action: BannerAction::ScreenRecording,
        }
    }

    pub fn screen_mismatch() -> Self {
        Self {
            kind: BannerKind::ScreenMismatch,
            hint: capture::PERMISSION_HINT_MISMATCH,
            action: BannerAction::ScreenRecording,
        }
    }

    pub fn input_missing() -> Self {
        Self {
            kind: BannerKind::InputMissing,
            hint: HINT_INPUT_MISSING,
            action: BannerAction::InputMonitoring,
        }
    }

    pub fn input_mismatch() -> Self {
        Self {
            kind: BannerKind::InputMismatch,
            hint: HINT_INPUT_MISMATCH,
            action: BannerAction::InputMonitoring,
        }
    }

    pub fn accessibility_missing() -> Self {
        Self {
            kind: BannerKind::AccessibilityMissing,
            hint: HINT_AX_MISSING,
            action: BannerAction::Accessibility,
        }
    }

    pub fn accessibility_mismatch() -> Self {
        Self {
            kind: BannerKind::AccessibilityMismatch,
            hint: HINT_AX_MISMATCH,
            action: BannerAction::Accessibility,
        }
    }

    pub fn combined(hid_mismatch: bool, ax_mismatch: bool) -> Self {
        let hint = match (hid_mismatch, ax_mismatch) {
            (true, true) => HINT_COMBINED_MISMATCH,
            (true, false) => HINT_COMBINED_INPUT_MISMATCH,
            (false, true) => HINT_COMBINED_AX_MISMATCH,
            (false, false) => HINT_COMBINED_MISSING,
        };
        Self {
            kind: BannerKind::Combined,
            hint,
            action: BannerAction::AppsAccess,
        }
    }
}

pub const HINT_INPUT_MISSING: &str =
    "Turn on Input Monitoring for Sherpa in System Settings → Privacy & Security.";
pub const HINT_INPUT_MISMATCH: &str =
    "Input Monitoring is on but Sherpa isn't receiving input. Turn it off and on, then Recheck.";
pub const HINT_AX_MISSING: &str =
    "Turn on Accessibility for Sherpa in System Settings → Privacy & Security.";
pub const HINT_AX_MISMATCH: &str =
    "Accessibility is on but Sherpa isn't watching the editor. Turn it off and on, then Recheck.";
pub const HINT_COMBINED_MISSING: &str =
    "Turn on Input Monitoring and Accessibility for Sherpa in Settings → Apps & Access.";
pub const HINT_COMBINED_MISMATCH: &str = "Input Monitoring and Accessibility are on but Sherpa isn't receiving editor activity. Recheck in Settings → Apps & Access.";
pub const HINT_COMBINED_INPUT_MISMATCH: &str = "Accessibility is off, and Input Monitoring is on but Sherpa isn't receiving input. Open Settings → Apps & Access.";
pub const HINT_COMBINED_AX_MISMATCH: &str = "Input Monitoring is off, and Accessibility is on but Sherpa isn't watching the editor. Open Settings → Apps & Access.";

/// Open the Settings pane for this banner, then retry dead hooks.
pub fn apply_banner_action(action: BannerAction, settings: &crate::settings::SettingsBridge) {
    match action {
        BannerAction::ScreenRecording => capture::open_screen_recording_settings(),
        BannerAction::InputMonitoring => {
            crate::input_monitor::request();
            crate::input_monitor::open_settings();
        }
        BannerAction::Accessibility => open_accessibility_settings(),
        BannerAction::AppsAccess => settings.open_apps_access(),
    }
    retry_live_hooks();
}

/// Retry HID tap install on the UI/main run loop, and wake the AX observer.
pub fn retry_live_hooks() {
    crate::hid_tap::retry_if_needed();
    crate::activity::request_ax_retry();
}

/// Background poll: when a grant appears, hop to the UI thread and reinstall.
pub fn spawn_retry_poll() {
    if cfg!(test) {
        return;
    }
    std::thread::Builder::new()
        .name("sherpa-hook-retry".into())
        .spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let health = HookHealth::live();
                let need_hid = health.hid_dead() && health.input_monitoring_granted;
                let need_ax = health.ax_mismatch();
                if need_ax {
                    crate::activity::request_ax_retry();
                }
                if let Some(handle) = crate::ui::portrait_app_handle() {
                    handle.update_urgent(move |_, _| {
                        if need_hid {
                            crate::hid_tap::retry_if_needed();
                        }
                    });
                }
            }
        })
        .ok();
}

fn live_screen_state() -> ScreenPermissionState {
    let gate = capture::PermissionPromptGate::default();
    capture::screen_permission_state(&gate)
}

fn live_ax_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::editor_ax::accessibility_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    {
        crate::editor_ax::open_accessibility_settings();
    }
}

/// `--scene` stills must not pick up the host's live TCC grants.
pub fn scene_snap() -> bool {
    std::env::args().any(|a| a == "--scene")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::ScreenPermissionState;

    fn health() -> HookHealth {
        HookHealth::ok()
    }

    #[test]
    fn healthy_hooks_have_no_banner_or_debug_gates() {
        let h = health();
        assert!(h.portrait_banner().is_none());
        assert!(h.debug_gates().is_empty());
        assert!(!h.hid_dead());
        assert!(!h.ax_dead());
    }

    #[test]
    fn screen_recording_outranks_input_and_accessibility() {
        let mut h = health();
        h.screen = ScreenPermissionState::Missing;
        h.hid_tap_active = false;
        h.input_monitoring_granted = false;
        h.accessibility_trusted = false;
        let banner = h
            .portrait_banner()
            .unwrap_or_else(|| panic!("screen banner"));
        assert_eq!(banner.kind, BannerKind::ScreenMissing);
        assert_eq!(banner.action, BannerAction::ScreenRecording);
        assert!(banner.hint.contains("Screen Recording"));
        assert_eq!(h.debug_gates(), vec!["hid_tap_off", "ax_off"]);
    }

    #[test]
    fn screen_mismatch_uses_existing_fix_copy() {
        let mut h = health();
        h.screen = ScreenPermissionState::SettingsOnPreflightOff;
        let banner = h.portrait_banner().unwrap_or_else(|| panic!("mismatch"));
        assert_eq!(banner.kind, BannerKind::ScreenMismatch);
        assert_eq!(banner.hint, capture::PERMISSION_HINT_MISMATCH);
    }

    #[test]
    fn input_monitoring_outranks_accessibility_when_screen_is_ok() {
        let mut h = health();
        h.hid_tap_active = false;
        h.input_monitoring_granted = false;
        let banner = h.portrait_banner().unwrap_or_else(|| panic!("im banner"));
        assert_eq!(banner.kind, BannerKind::InputMissing);
        assert_eq!(banner.action, BannerAction::InputMonitoring);
        assert_eq!(banner.hint, HINT_INPUT_MISSING);

        h.accessibility_trusted = false;
        let combined = h.portrait_banner().unwrap_or_else(|| panic!("combined"));
        assert_eq!(combined.kind, BannerKind::Combined);
        assert_eq!(combined.action, BannerAction::AppsAccess);
        assert_eq!(combined.action.label(), "Open Apps & Access");
        assert_eq!(combined.hint, HINT_COMBINED_MISSING);
    }

    #[test]
    fn mismatch_copy_when_grant_is_on_but_hook_is_dead() {
        let mut h = health();
        h.hid_tap_active = false;
        h.input_monitoring_granted = true;
        let im = h.portrait_banner().unwrap_or_else(|| panic!("im mismatch"));
        assert_eq!(im.kind, BannerKind::InputMismatch);
        assert_eq!(im.hint, HINT_INPUT_MISMATCH);

        h.hid_tap_active = true;
        h.accessibility_trusted = true;
        h.ax_observer_attached = false;
        h.watched_pid = 42;
        let ax = h.portrait_banner().unwrap_or_else(|| panic!("ax mismatch"));
        assert_eq!(ax.kind, BannerKind::AccessibilityMismatch);
        assert_eq!(ax.hint, HINT_AX_MISMATCH);
        assert_eq!(h.debug_gates(), vec!["ax_off"]);
    }

    #[test]
    fn ax_off_without_a_watched_editor_still_banners_when_untrusted() {
        let mut h = health();
        h.accessibility_trusted = false;
        h.ax_observer_attached = false;
        h.watched_pid = 0;
        assert!(h.ax_dead());
        let banner = h.portrait_banner().unwrap_or_else(|| panic!("ax"));
        assert_eq!(banner.kind, BannerKind::AccessibilityMissing);
        assert_eq!(banner.hint, HINT_AX_MISSING);
    }

    #[test]
    fn trusted_ax_without_a_watched_pid_is_not_dead() {
        let mut h = health();
        h.ax_observer_attached = false;
        h.watched_pid = 0;
        assert!(!h.ax_dead());
        assert!(h.portrait_banner().is_none());
    }

    #[test]
    fn banner_copy_never_says_frontmost() {
        let banners = [
            HookBanner::screen_missing(),
            HookBanner::screen_mismatch(),
            HookBanner::input_missing(),
            HookBanner::input_mismatch(),
            HookBanner::accessibility_missing(),
            HookBanner::accessibility_mismatch(),
            HookBanner::combined(false, false),
            HookBanner::combined(true, true),
            HookBanner::combined(true, false),
            HookBanner::combined(false, true),
        ];
        for banner in banners {
            let blob = format!("{} {}", banner.hint, banner.action.label()).to_ascii_lowercase();
            assert!(!blob.contains("frontmost"), "{}", banner.hint);
            assert!(!blob.contains("in front"), "{}", banner.hint);
            assert!(banner.hint.contains("Sherpa") || banner.hint.contains("Screen Recording"));
            assert!(banner.hint.len() <= 150, "{}", banner.hint);
        }
    }
}

#[cfg(test)]
mod pbt {
    use super::*;
    use crate::capture::ScreenPermissionState;
    use hegel::TestCase;
    use hegel::generators as gs;

    fn draw_health(tc: &TestCase) -> HookHealth {
        let screen = match tc.draw(gs::sampled_from(vec![0u8, 1, 2])) {
            0 => ScreenPermissionState::Granted,
            1 => ScreenPermissionState::Missing,
            _ => ScreenPermissionState::SettingsOnPreflightOff,
        };
        HookHealth {
            screen,
            input_monitoring_granted: tc.draw(gs::booleans()),
            hid_tap_active: tc.draw(gs::booleans()),
            accessibility_trusted: tc.draw(gs::booleans()),
            ax_observer_attached: tc.draw(gs::booleans()),
            watched_pid: if tc.draw(gs::booleans()) { 7 } else { 0 },
        }
    }

    #[hegel::test(test_cases = 48)]
    fn banner_priority_is_deterministic(tc: TestCase) {
        let h = draw_health(&tc);
        let a = h.portrait_banner();
        let b = h.portrait_banner();
        assert_eq!(a, b);
        match a {
            None => {
                assert!(!h.screen_blocked());
                assert!(!h.hid_dead());
                assert!(!h.ax_dead());
            }
            Some(banner) => {
                if h.screen_blocked() {
                    assert!(matches!(
                        banner.kind,
                        BannerKind::ScreenMissing | BannerKind::ScreenMismatch
                    ));
                } else if h.hid_dead() && h.ax_dead() {
                    assert_eq!(banner.kind, BannerKind::Combined);
                    assert_eq!(banner.action, BannerAction::AppsAccess);
                } else if h.hid_dead() {
                    assert!(matches!(
                        banner.kind,
                        BannerKind::InputMissing | BannerKind::InputMismatch
                    ));
                } else {
                    assert!(h.ax_dead());
                    assert!(matches!(
                        banner.kind,
                        BannerKind::AccessibilityMissing | BannerKind::AccessibilityMismatch
                    ));
                }
                let lower = banner.hint.to_ascii_lowercase();
                assert!(!lower.contains("frontmost"));
                assert!(!lower.contains("in front"));
            }
        }
    }

    #[hegel::test(test_cases = 32)]
    fn debug_gates_match_dead_hooks(tc: TestCase) {
        let h = draw_health(&tc);
        let gates = h.debug_gates();
        assert_eq!(gates.contains(&"hid_tap_off"), h.hid_dead());
        assert_eq!(gates.contains(&"ax_off"), h.ax_dead());
        if h.hid_dead() && h.ax_dead() {
            assert_eq!(gates, vec!["hid_tap_off", "ax_off"]);
        }
    }

    #[hegel::test(test_cases = 48)]
    fn banner_layout_is_zero_when_healthy_and_pushes_when_blocked(tc: TestCase) {
        let h = draw_health(&tc);
        let banner = h.portrait_banner();
        let titlebar_h = 38.0;
        let banner_h = if banner.is_some() {
            tc.draw(gs::floats::<f32>().min_value(48.0).max_value(120.0))
        } else {
            0.0
        };
        let (banner_y, place_y, laid_h) = crate::ui::portrait_stack(titlebar_h, banner_h);
        assert_eq!(laid_h, banner_h);
        assert_eq!(banner_y, titlebar_h);
        if banner.is_none() {
            assert!(!h.screen_blocked());
            assert!(!h.hid_dead());
            assert!(!h.ax_dead());
            assert_eq!(banner_h, 0.0);
            assert_eq!(place_y, titlebar_h);
        } else {
            assert!(banner_h > 0.0);
            assert!(banner_y < place_y);
            assert_eq!(place_y, titlebar_h + banner_h);
            if h.screen_blocked() {
                assert!(matches!(
                    banner.map(|b| b.kind),
                    Some(BannerKind::ScreenMissing | BannerKind::ScreenMismatch)
                ));
            } else if h.hid_dead() && h.ax_dead() {
                assert_eq!(banner.map(|b| b.kind), Some(BannerKind::Combined));
            } else if h.hid_dead() {
                assert!(matches!(
                    banner.map(|b| b.kind),
                    Some(BannerKind::InputMissing | BannerKind::InputMismatch)
                ));
            } else {
                assert!(h.ax_dead());
                assert!(matches!(
                    banner.map(|b| b.kind),
                    Some(BannerKind::AccessibilityMissing | BannerKind::AccessibilityMismatch)
                ));
            }
        }
    }

    #[hegel::test(test_cases = 24)]
    fn retry_predicate_only_when_grant_returns(tc: TestCase) {
        let active = tc.draw(gs::booleans());
        let granted = tc.draw(gs::booleans());
        let retry = crate::hid_tap::should_retry_install(active, granted);
        assert_eq!(retry, !active && granted);
        // A successful install stays installed across extra retry checks.
        if active {
            assert!(!crate::hid_tap::should_retry_install(true, granted));
        }
    }
}
