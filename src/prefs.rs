//! Persisted Sherpa preferences (Settings five sections).
//!
//! File: `$HOME/Library/Application Support/com.zgotsch.sherpa/settings.json`
//! (override with `SHERPA_SETTINGS_PATH`; test mode defaults to a disposable temp path).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::capture::allowlist::{self, AllowedApp};

/// One-line privacy statement shown at the top of Settings (and Stageshow).
pub const PRIVACY_STATEMENT: &str =
    "Sherpa only captures allowlisted editors, and never when paused.";

/// Teaching = explain as you go; Reference = answer when asked, quieter otherwise.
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
    /// Comment now / explicit poke only.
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

fn settings_path() -> PathBuf {
    if let Ok(path) = std::env::var("SHERPA_SETTINGS_PATH") {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if crate::test_mode::enabled() {
        return std::env::temp_dir().join(format!(
            "sherpa-settings-test-{}.json",
            std::process::id()
        ));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library/Application Support/com.zgotsch.sherpa/settings.json")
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

    #[test]
    fn labels_match_stageshow_copy() {
        assert_eq!(CoachMode::Teaching.label(), "Teaching");
        assert_eq!(CoachMode::Reference.label(), "Reference");
        assert_eq!(InterruptLevel::OnlyWhenAsked.label(), "Only when asked");
        assert_eq!(InterruptLevel::AlsoWhenStuck.label(), "Also when stuck");
        assert_eq!(InterruptLevel::AlsoWhenIErr.label(), "Also when I err");
        assert_eq!(WindowPosition::BottomRight.label(), "Bottom right");
    }
}
