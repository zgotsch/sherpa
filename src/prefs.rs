//! Persisted Sherpa preferences (Settings five sections).
//!
//! File: `$HOME/Library/Application Support/com.zgotsch.sherpa/settings.json`
//!
//! `SHERPA_SETTINGS_PATH` is honored **only** when `SHERPA_TEST_MODE` is on
//! (same policy as tray / Keychain identity overrides). Test mode without an
//! explicit path still writes a disposable temp file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::capture::allowlist::{self, AllowedApp};

/// One-line privacy statement shown at the top of Settings (and Stageshow).
pub const PRIVACY_STATEMENT: &str =
    "Sherpa only captures allowlisted editors, and never when paused.";

/// Teaching = more why when it matters; Reference = short pointers, quieter otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CoachMode {
    #[default]
    Teaching,
    Reference,
}

impl CoachMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Teaching => "Teaching",
            Self::Reference => "Reference",
        }
    }
}

/// When the coach may interrupt without an explicit ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterruptLevel {
    /// Ask Sherpa / explicit poke only.
    #[default]
    OnlyWhenAsked,
    /// Also when the editor looks stuck.
    AlsoWhenStuck,
    /// Also when error-ish titles / broader cadence fire.
    AlsoWhenIErr,
}

impl InterruptLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnlyWhenAsked => "Only when asked",
            Self::AlsoWhenStuck => "Also when stuck",
            Self::AlsoWhenIErr => "Also when I err",
        }
    }

    /// Whether a cadence trigger may auto-fire a decide under this interrupt level.
    pub fn allows_trigger(self, trigger: crate::cadence::Trigger) -> bool {
        use crate::cadence::Trigger;
        match self {
            Self::OnlyWhenAsked => false,
            Self::AlsoWhenStuck => matches!(
                trigger,
                Trigger::IdleAfterErrorHint | Trigger::Heartbeat
            ),
            Self::AlsoWhenIErr => true,
        }
    }

    /// Coach-loop gate: Ask Sherpa (`force_speak`) always runs; otherwise the
    /// interrupt level must allow this cadence trigger.
    pub fn allows_coach_decide(
        self,
        force_speak: bool,
        trigger: crate::cadence::Trigger,
    ) -> bool {
        force_speak || self.allows_trigger(trigger)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowPosition {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

impl WindowPosition {
    pub fn label(self) -> &'static str {
        match self {
            Self::BottomRight => "Bottom right",
            Self::BottomLeft => "Bottom left",
            Self::TopRight => "Top right",
            Self::TopLeft => "Top left",
        }
    }

    pub fn overlay_placement(self) -> rune::OverlayPlacement {
        use rune::{Align, OverlayPlacement, ScreenEdge};
        let (edge, align) = match self {
            Self::BottomRight => (ScreenEdge::Bottom, Align::End),
            Self::BottomLeft => (ScreenEdge::Bottom, Align::Start),
            Self::TopRight => (ScreenEdge::Top, Align::End),
            Self::TopLeft => (ScreenEdge::Top, Align::Start),
        };
        OverlayPlacement::Edge {
            edge,
            margin: 24.0,
            align,
            inset: 24.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputModality {
    #[default]
    VoiceAndTyping,
    TypingOnly,
}

impl InputModality {
    /// Labels kept for when voice Input controls return to Settings.
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::VoiceAndTyping => "Voice + typing",
            Self::TypingOnly => "Typing only",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    pub coach_mode: CoachMode,
    pub interrupt_level: InterruptLevel,
    pub allowlist: Vec<AllowedApp>,
    pub always_on_top: bool,
    pub window_position: WindowPosition,
    pub input_modality: InputModality,
    /// Stub until voice lands — display only.
    pub push_to_talk_key: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            coach_mode: CoachMode::Teaching,
            interrupt_level: InterruptLevel::OnlyWhenAsked,
            allowlist: allowlist::default_allowlist_entries(),
            always_on_top: false,
            window_position: WindowPosition::BottomRight,
            input_modality: InputModality::VoiceAndTyping,
            push_to_talk_key: "Right Option".into(),
        }
    }
}

/// Resolve the prefs path. `explicit_settings_path` is only used when test mode
/// is on (mirrors tray / Keychain override policy).
pub fn resolve_settings_path(
    test_mode: bool,
    explicit_settings_path: Option<&str>,
    process_id: u32,
    home: &Path,
) -> PathBuf {
    if test_mode {
        if let Some(path) = explicit_settings_path.map(str::trim).filter(|p| !p.is_empty()) {
            return PathBuf::from(path);
        }
        return std::env::temp_dir().join(format!("sherpa-settings-test-{process_id}.json"));
    }
    home.join("Library/Application Support/com.zgotsch.sherpa/settings.json")
}

fn settings_path() -> PathBuf {
    let explicit = std::env::var("SHERPA_SETTINGS_PATH").ok();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    resolve_settings_path(
        crate::test_mode::enabled(),
        explicit.as_deref(),
        std::process::id(),
        &home,
    )
}

fn load_from(path: &Path) -> Prefs {
    let Ok(text) = fs::read_to_string(path) else {
        return Prefs::default();
    };
    match serde_json::from_str::<Prefs>(&text) {
        Ok(mut prefs) => {
            if prefs.allowlist.is_empty() {
                prefs.allowlist = allowlist::default_allowlist_entries();
            }
            if prefs.push_to_talk_key.trim().is_empty() {
                prefs.push_to_talk_key = "Right Option".into();
            }
            prefs
        }
        Err(err) => {
            eprintln!(
                "sherpa: settings.json unreadable ({err}) — using defaults ({})",
                path.display()
            );
            Prefs::default()
        }
    }
}

fn save_to(path: &Path, prefs: &Prefs) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(prefs).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

static STORE: OnceLock<Mutex<Prefs>> = OnceLock::new();

fn store() -> &'static Mutex<Prefs> {
    STORE.get_or_init(|| {
        let path = settings_path();
        let prefs = load_from(&path);
        allowlist::install(prefs.allowlist.clone());
        Mutex::new(prefs)
    })
}

/// Load prefs into the process store (and install the allowlist gate). Idempotent.
pub fn init() -> Prefs {
    current()
}

pub fn current() -> Prefs {
    store()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn update(mutator: impl FnOnce(&mut Prefs)) -> Prefs {
    let mut guard = store().lock().unwrap_or_else(|e| e.into_inner());
    mutator(&mut guard);
    allowlist::install(guard.allowlist.clone());
    let path = settings_path();
    if let Err(err) = save_to(&path, &guard) {
        eprintln!("sherpa: failed to save settings ({}): {err}", path.display());
    }
    guard.clone()
}

pub fn coach_mode() -> CoachMode {
    current().coach_mode
}

pub fn interrupt_level() -> InterruptLevel {
    current().interrupt_level
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cadence::Trigger;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("sherpa-prefs-{tag}-{nanos}.json"))
    }

    #[test]
    fn defaults_include_six_editors_and_privacy_copy() {
        let prefs = Prefs::default();
        assert_eq!(prefs.allowlist.len(), 6);
        assert!(PRIVACY_STATEMENT.contains("allowlisted"));
        assert_eq!(prefs.coach_mode, CoachMode::Teaching);
        assert_eq!(prefs.interrupt_level, InterruptLevel::OnlyWhenAsked);
    }

    #[test]
    fn interrupt_level_gates_cadence_triggers() {
        assert!(!InterruptLevel::OnlyWhenAsked.allows_trigger(Trigger::Heartbeat));
        assert!(InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::IdleAfterErrorHint));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::FocusEnteredAllowlist));
        assert!(InterruptLevel::AlsoWhenIErr.allows_trigger(Trigger::SubstantialTitleChange));
    }

    #[test]
    fn coach_loop_honors_interrupt_level_unless_force_speak() {
        let stuck = Trigger::IdleAfterErrorHint;
        let focus = Trigger::FocusEnteredAllowlist;
        assert!(
            !InterruptLevel::OnlyWhenAsked.allows_coach_decide(false, stuck),
            "Only when asked must suppress proactive cadence"
        );
        assert!(
            InterruptLevel::OnlyWhenAsked.allows_coach_decide(true, stuck),
            "Ask Sherpa / force_speak must bypass interrupt gating"
        );
        assert!(InterruptLevel::AlsoWhenStuck.allows_coach_decide(false, stuck));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_coach_decide(false, focus));
        assert!(InterruptLevel::AlsoWhenIErr.allows_coach_decide(false, focus));
    }

    #[test]
    fn settings_path_override_requires_test_mode() {
        let home = PathBuf::from("/tmp/sherpa-home-fixture");
        let spoof = "/tmp/sherpa-spoof-settings.json";
        let prod = resolve_settings_path(false, Some(spoof), 42, &home);
        assert_eq!(
            prod,
            home.join("Library/Application Support/com.zgotsch.sherpa/settings.json"),
            "SHERPA_SETTINGS_PATH must be ignored without SHERPA_TEST_MODE"
        );
        let test_explicit = resolve_settings_path(true, Some(spoof), 42, &home);
        assert_eq!(test_explicit, PathBuf::from(spoof));
        let test_default = resolve_settings_path(true, None, 42, &home);
        assert_eq!(
            test_default,
            std::env::temp_dir().join("sherpa-settings-test-42.json")
        );
    }

    #[test]
    fn round_trip_settings_json() {
        let path = unique_path("round");
        let mut allowlist = Prefs::default().allowlist;
        allowlist.push(AllowedApp::new("Demo", "com.example.Demo"));
        let prefs = Prefs {
            coach_mode: CoachMode::Reference,
            interrupt_level: InterruptLevel::AlsoWhenStuck,
            always_on_top: true,
            window_position: WindowPosition::TopLeft,
            allowlist,
            ..Prefs::default()
        };
        assert!(
            save_to(&path, &prefs).is_ok(),
            "settings.json save should succeed"
        );
        let loaded = load_from(&path);
        assert_eq!(loaded.coach_mode, CoachMode::Reference);
        assert_eq!(loaded.interrupt_level, InterruptLevel::AlsoWhenStuck);
        assert!(loaded.always_on_top);
        assert_eq!(loaded.window_position, WindowPosition::TopLeft);
        assert!(
            loaded
                .allowlist
                .iter()
                .any(|a| a.bundle_id == "com.example.Demo")
        );
        let _ = fs::remove_file(&path);
    }

}
