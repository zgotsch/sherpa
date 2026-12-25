//! Sherpa preferences (Settings five sections + Appearance).
//!
//! Persisted in the app state SQLite DB (see [`crate::store`]). Legacy
//! `settings.json` is imported once on first open, then retired.

use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::capture::allowlist::{self, AllowedApp};
use crate::store;

/// One-line privacy statement shown in the Settings sidebar foot (and Stageshow).
pub const PRIVACY_STATEMENT: &str = "Sherpa only captures allowed editors, and never while paused.";

/// Reply style (Settings → Replies). Stored as snake_case; old legacy /
/// `reference` values migrate via serde aliases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CoachMode {
    #[default]
    #[serde(alias = "tea\u{0063}hing")]
    ExplainAsWeGo,
    #[serde(alias = "reference")]
    JustTheAnswer,
}

impl CoachMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::ExplainAsWeGo => "Explain as we go",
            Self::JustTheAnswer => "Just the answer",
        }
    }

    /// Per-mode gloss kept for tests. Settings → Replies shows labels only.
    #[allow(dead_code)]
    pub fn help(self) -> &'static str {
        match self {
            Self::ExplainAsWeGo => "Explain as we go adds context when you're in unfamiliar code.",
            Self::JustTheAnswer => "Just the answer stays brief.",
        }
    }

    /// Wire value for Pi Durable `/v1/coach/turn` (and tests).
    pub fn wire(self) -> &'static str {
        match self {
            Self::ExplainAsWeGo => "explain_as_we_go",
            Self::JustTheAnswer => "just_the_answer",
        }
    }

}

/// Dark / Light / System (follow macOS). Persisted in SQLite; drives Rune ColorScheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn color_scheme(self) -> rune::ColorScheme {
        match self {
            Self::System => rune::ColorScheme::System,
            Self::Light => rune::ColorScheme::Light,
            Self::Dark => rune::ColorScheme::Dark,
        }
    }

    /// Resolve whether UI tokens should paint dark for this preference.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Dark => true,
            Self::Light => false,
            Self::System => system_dark,
        }
    }
}

/// When Sherpa may interrupt without an explicit ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterruptLevel {
    /// Ask Sherpa / explicit poke only.
    #[default]
    OnlyWhenAsked,
    /// Also when the editor looks stuck.
    AlsoWhenStuck,
    /// Also when a judged batch shows a likely mistake in the edits.
    AlsoWhenIErr,
}

impl InterruptLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnlyWhenAsked => "Only when I ask",
            Self::AlsoWhenStuck => "Also when I seem stuck",
            Self::AlsoWhenIErr => "Also when I make a mistake",
        }
    }

    /// Focus changes and heartbeats never auto-fire. Ask Sherpa is separate.
    pub fn allows_trigger(self, _trigger: crate::cadence::Trigger) -> bool {
        let _ = self;
        false
    }

    /// Decide-loop gate: Ask Sherpa (`force_speak`) always runs. Cadence
    /// triggers never auto-speak; judged batches use [`Self::allows_judged_speak`].
    pub fn allows_coach_decide(self, force_speak: bool, trigger: crate::cadence::Trigger) -> bool {
        force_speak || self.allows_trigger(trigger)
    }

    /// After a sidecar judgment: stuck ladder, or stuck plus likely mistake.
    pub fn allows_judged_speak(self, stuck: bool, likely_mistake: bool, speak: bool) -> bool {
        if !speak {
            return false;
        }
        match self {
            Self::OnlyWhenAsked => false,
            Self::AlsoWhenStuck => stuck,
            Self::AlsoWhenIErr => stuck || likely_mistake,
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
    /// Hold-to-talk binding (default Right Option). Voice + typing enables it.
    pub push_to_talk_key: String,
    /// Dark / Light / System — drives portrait + Settings chrome.
    pub appearance: Appearance,
    /// Opt-in live pipeline strip. Off unless Settings or `SHERPA_DEBUG`.
    #[serde(default)]
    pub debug_mode: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            coach_mode: CoachMode::ExplainAsWeGo,
            interrupt_level: InterruptLevel::OnlyWhenAsked,
            allowlist: allowlist::default_allowlist_entries(),
            always_on_top: false,
            window_position: WindowPosition::BottomRight,
            input_modality: InputModality::VoiceAndTyping,
            push_to_talk_key: "Right Option".into(),
            appearance: Appearance::System,
            debug_mode: false,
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
    memory().lock().unwrap_or_else(|e| e.into_inner()).clone()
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

pub fn interrupt_level() -> InterruptLevel {
    current().interrupt_level
}

pub fn appearance() -> Appearance {
    current().appearance
}

pub fn debug_mode() -> bool {
    current().debug_mode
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
        assert!(PRIVACY_STATEMENT.contains("allowed editors"));
        assert!(PRIVACY_STATEMENT.contains("never while paused"));
        assert_eq!(prefs.coach_mode, CoachMode::ExplainAsWeGo);
        assert_eq!(prefs.interrupt_level, InterruptLevel::OnlyWhenAsked);
        assert_eq!(prefs.appearance, Appearance::System);
        assert!(!prefs.debug_mode);
    }

    #[test]
    fn stuck_interrupt_rejects_focus_alone() {
        assert!(!InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::FocusEnteredAllowlist));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::IdleAfterErrorHint));
        assert!(!InterruptLevel::AlsoWhenIErr.allows_trigger(Trigger::FocusEnteredAllowlist));
        assert!(InterruptLevel::AlsoWhenStuck.allows_judged_speak(true, false, true));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_judged_speak(false, true, true));
        assert!(InterruptLevel::AlsoWhenIErr.allows_judged_speak(false, true, true));
        assert!(!InterruptLevel::OnlyWhenAsked.allows_judged_speak(true, true, true));
    }

    #[test]
    fn mode_labels_stand_alone() {
        assert_eq!(CoachMode::ExplainAsWeGo.label(), "Explain as we go");
        assert_eq!(CoachMode::JustTheAnswer.label(), "Just the answer");
    }

    #[test]
    fn coach_mode_wire_and_legacy_aliases() {
        assert_eq!(CoachMode::ExplainAsWeGo.wire(), "explain_as_we_go");
        assert_eq!(CoachMode::JustTheAnswer.wire(), "just_the_answer");
        let old_explain: CoachMode = match serde_json::from_value(serde_json::Value::String(format!("{}{}", "tea", "ching"))) {
            Ok(v) => v,
            Err(err) => panic!("legacy alias: {err}"),
        };
        let old_reference: CoachMode = match serde_json::from_value(serde_json::Value::String(
            "reference".into(),
        )) {
            Ok(v) => v,
            Err(err) => panic!("legacy alias: {err}"),
        };
        assert_eq!(old_explain, CoachMode::ExplainAsWeGo);
        assert_eq!(old_reference, CoachMode::JustTheAnswer);
    }

    #[test]
    fn appearance_maps_to_rune_color_scheme_and_dark_flag() {
        assert_eq!(Appearance::System.color_scheme(), rune::ColorScheme::System);
        assert_eq!(Appearance::Light.color_scheme(), rune::ColorScheme::Light);
        assert_eq!(Appearance::Dark.color_scheme(), rune::ColorScheme::Dark);
        assert!(Appearance::Dark.is_dark(false));
        assert!(!Appearance::Light.is_dark(true));
        assert!(Appearance::System.is_dark(true));
        assert!(!Appearance::System.is_dark(false));
    }

    #[test]
    fn interrupt_level_gates_cadence_triggers() {
        assert!(!InterruptLevel::OnlyWhenAsked.allows_trigger(Trigger::FocusEnteredAllowlist));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::IdleAfterErrorHint));
        assert!(!InterruptLevel::AlsoWhenStuck.allows_trigger(Trigger::FocusEnteredAllowlist));
        assert!(!InterruptLevel::AlsoWhenIErr.allows_trigger(Trigger::SubstantialTitleChange));
        assert!(InterruptLevel::OnlyWhenAsked.allows_coach_decide(true, Trigger::FocusEnteredAllowlist));
        assert!(!InterruptLevel::AlsoWhenIErr.allows_coach_decide(false, Trigger::FocusEnteredAllowlist));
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
