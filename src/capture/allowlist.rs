//! Frontmost-app allowlist for capture gating.
//!
//! Features: F5 (allowlist gate — no capture / no OpenAI off-list).
//!
//! Defaults are the six coding editors below. Users edit the list in Settings
//! (persisted via [`crate::prefs`]). Every capture path must call [`is_allowed`]
//! (or return `NotAllowlisted`) before imaging.

use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// A coding app we are willing to image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedApp {
    pub display_name: String,
    pub bundle_id: String,
}

impl AllowedApp {
    pub fn new(display_name: impl Into<String>, bundle_id: impl Into<String>) -> Self {
        Self {
            display_name: display_name.into(),
            bundle_id: bundle_id.into(),
        }
    }
}

/// Built-in defaults (today's six editors). Bundle IDs confirmed where installed.
pub fn default_allowlist_entries() -> Vec<AllowedApp> {
    vec![
        AllowedApp::new("VS Code", "com.microsoft.VSCode"),
        AllowedApp::new("VS Code Insiders", "com.microsoft.VSCodeInsiders"),
        AllowedApp::new("Zed", "dev.zed.Zed"),
        AllowedApp::new("Zed Preview", "dev.zed.Zed-Preview"),
        AllowedApp::new("Cursor / Grok Build", "com.todesktop.230313mzl4w4u92"),
        AllowedApp::new("Cursor", "com.anysphere.cursor"),
    ]
}

/// Bundle id of the scriptable E2E testing editor. Never on the product default list.
pub const TESTING_EDITOR_BUNDLE_ID: &str = "com.zgotsch.sherpa.testing-editor";
pub const TESTING_EDITOR_DISPLAY_NAME: &str = "Sherpa Testing Editor";

fn e2e_testing_editor_enabled() -> bool {
    crate::test_mode::enabled()
        && matches!(
            std::env::var("SHERPA_E2E")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "1" | "true" | "yes" | "on"
        )
}

fn merge_testing_editor(list: &mut Vec<AllowedApp>) {
    if !e2e_testing_editor_enabled() {
        return;
    }
    if list
        .iter()
        .any(|app| app.bundle_id.eq_ignore_ascii_case(TESTING_EDITOR_BUNDLE_ID))
    {
        return;
    }
    list.push(AllowedApp::new(
        TESTING_EDITOR_DISPLAY_NAME,
        TESTING_EDITOR_BUNDLE_ID,
    ));
}

static ACTIVE: OnceLock<Mutex<Vec<AllowedApp>>> = OnceLock::new();

fn active() -> &'static Mutex<Vec<AllowedApp>> {
    ACTIVE.get_or_init(|| Mutex::new(default_allowlist_entries()))
}

/// Replace the runtime allowlist (called from prefs load/save).
pub fn install(entries: Vec<AllowedApp>) {
    let mut list = if entries.is_empty() {
        default_allowlist_entries()
    } else {
        entries
    };
    merge_testing_editor(&mut list);
    *active().lock().unwrap_or_else(|e| e.into_inner()) = list;
}

/// Snapshot of the live allowlist.
pub fn current() -> Vec<AllowedApp> {
    active().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn is_allowed(bundle_id: &str) -> Option<AllowedApp> {
    current()
        .into_iter()
        .find(|app| app.bundle_id.eq_ignore_ascii_case(bundle_id))
}

/// Display names for UI chrome (portrait debug footer removed in P0).
#[allow(dead_code)]
pub fn allowlist_labels() -> Vec<String> {
    current().into_iter().map(|a| a.display_name).collect()
}

/// Add an app if its bundle id is not already present. Returns true when inserted.
pub fn add_app(app: AllowedApp) -> bool {
    let mut guard = active().lock().unwrap_or_else(|e| e.into_inner());
    if guard
        .iter()
        .any(|a| a.bundle_id.eq_ignore_ascii_case(&app.bundle_id))
    {
        return false;
    }
    guard.push(app);
    true
}

/// Remove by bundle id (case-insensitive). Returns true when something was removed.
pub fn remove_bundle(bundle_id: &str) -> bool {
    let mut guard = active().lock().unwrap_or_else(|e| e.into_inner());
    let before = guard.len();
    guard.retain(|a| !a.bundle_id.eq_ignore_ascii_case(bundle_id));
    guard.len() != before
}

/// Global allowlist is process-wide; serialize tests that mutate it.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Install the default list under [`TEST_LOCK`] for the duration of `body`.
#[cfg(test)]
pub(crate) fn with_defaults(body: impl FnOnce()) {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    install(default_allowlist_entries());
    body();
    install(default_allowlist_entries());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f5_known_editors_are_allowed_case_insensitive() {
        with_defaults(|| {
            for id in [
                "dev.zed.Zed",
                "DEV.ZED.ZED",
                "com.microsoft.VSCode",
                "com.anysphere.cursor",
                "com.todesktop.230313mzl4w4u92",
            ] {
                assert!(is_allowed(id).is_some(), "expected {id} on allowlist");
            }
        });
    }

    #[test]
    fn f5_unknown_apps_are_rejected() {
        with_defaults(|| {
            for id in ["com.apple.Safari", "com.spotify.client", ""] {
                assert!(is_allowed(id).is_none(), "expected {id} off allowlist");
            }
        });
    }

    #[test]
    fn add_and_remove_frontmost_style_entry() {
        with_defaults(|| {
            assert!(add_app(AllowedApp::new("Safari", "com.apple.Safari")));
            assert!(is_allowed("com.apple.Safari").is_some());
            assert!(!add_app(AllowedApp::new(
                "Safari again",
                "com.apple.Safari"
            )));
            assert!(remove_bundle("com.apple.Safari"));
            assert!(is_allowed("com.apple.Safari").is_none());
        });
    }

    #[test]
    fn defaults_are_six_editors() {
        assert_eq!(default_allowlist_entries().len(), 6);
    }
}
