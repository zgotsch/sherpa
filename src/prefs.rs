//! Sherpa preferences (Settings five sections).
//!
//! Persisted in the app state SQLite DB (see [`crate::store`]). Legacy
//! `settings.json` is imported once on first open, then retired.

use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::capture::allowlist::{self, AllowedApp};
use crate::store;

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

static STORE: OnceLock<Mutex<Prefs>> = OnceLock::new();

fn memory() -> &'static Mutex<Prefs> {
    STORE.get_or_init(|| {
        // Opens SQLite (with one-time settings.json import) and installs allowlist.
        let prefs = store::init();
        Mutex::new(prefs)
    })
}

/// Load prefs into the process store (and install the allowlist gate). Idempotent.
pub fn init() -> Prefs {
    current()
}

pub fn current() -> Prefs {
    memory()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn update(mutator: impl FnOnce(&mut Prefs)) -> Prefs {
    let mut guard = memory().lock().unwrap_or_else(|e| e.into_inner());
    mutator(&mut guard);
    // Persist to SQLite; store::save_prefs also refreshes the live allowlist gate.
    if let Err(err) = store::save_prefs(&guard) {
        eprintln!("sherpa: failed to save prefs to SQLite: {err}");
        // Still install the in-memory allowlist so the privacy gate tracks Settings.
        allowlist::install(guard.allowlist.clone());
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
    use std::path::PathBuf;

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
    fn state_db_path_policy_matches_store() {
        let home = PathBuf::from("/tmp/sherpa-home-fixture");
        let spoof = "/tmp/sherpa-spoof-state.db";
        let prod = store::resolve_state_db_path(false, Some(spoof), 42, &home);
        assert_eq!(
            prod,
            home.join("Library/Application Support/com.zgotsch.sherpa/sherpa.db"),
            "SHERPA_STATE_DB must be ignored without SHERPA_TEST_MODE"
        );
        let test_explicit = store::resolve_state_db_path(true, Some(spoof), 42, &home);
        assert_eq!(test_explicit, PathBuf::from(spoof));
        let test_default = store::resolve_state_db_path(true, None, 42, &home);
        assert_eq!(
            test_default,
            std::env::temp_dir().join("sherpa-state-test-42.db")
        );
    }
}
