//! Minimal isolation knobs for automated verification / parallel agents.
//!
//! Product defaults stay unchanged unless `SHERPA_TEST_MODE=1` (or `true`/`yes`).
//! When test mode is on, unset overrides fall back to disposable names so a
//! verification run does not share the user's tray id, Keychain service, or
//! sidecar SQLite with a live dogfood instance.
//!
//! Test mode does **not** skip `install_live()`, the HID tap, observer threads,
//! `sherpa-decide`, or SQLite persistence. Those stay on in the live binary.
//!
//! `SHERPA_TRAY_ID` / `SHERPA_KEYCHAIN_SERVICE` / `SHERPA_STATE_DB` are
//! ignored unless test mode is on, so a stray env cannot spoof production
//! identities or redirect the app state DB.

use std::sync::atomic::{AtomicBool, Ordering};

static WARNED: AtomicBool = AtomicBool::new(false);

/// True when this process opted into disposable identity for tests.
pub fn enabled() -> bool {
    matches!(
        std::env::var("SHERPA_TEST_MODE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn warn_once(msg: &str) {
    if WARNED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        eprintln!("sherpa: test mode — {msg}");
    }
}

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Pure resolver so tests can prove override policy without racing ambient env.
pub fn resolve_identity_override(
    test_mode: bool,
    explicit: Option<String>,
    disposable: impl FnOnce() -> String,
) -> Option<String> {
    if !test_mode {
        // Production: ignore explicit spoof overrides.
        return None;
    }
    Some(explicit.unwrap_or_else(disposable))
}

/// Override for menu-bar tray id, if any.
pub fn tray_id_override() -> Option<String> {
    resolve_identity_override(enabled(), env_nonempty("SHERPA_TRAY_ID"), || {
        warn_once("using disposable tray / Keychain identities");
        format!("com.zgotsch.sherpa.test.{}", std::process::id())
    })
}

/// Override for Keychain service name, if any.
pub fn keychain_service_override() -> Option<String> {
    resolve_identity_override(enabled(), env_nonempty("SHERPA_KEYCHAIN_SERVICE"), || {
        warn_once("using disposable tray / Keychain identities");
        format!("com.zgotsch.sherpa.test.{}", std::process::id())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_ignores_explicit_override_when_test_mode_off() {
        assert_eq!(
            resolve_identity_override(false, Some("com.evil.spoof".into()), || {
                panic!("disposable must not run")
            }),
            None
        );
    }

    #[test]
    fn resolve_honors_explicit_override_when_test_mode_on() {
        assert_eq!(
            resolve_identity_override(true, Some("com.zgotsch.sherpa.test.ci".into()), || {
                panic!("disposable must not run when explicit set")
            }),
            Some("com.zgotsch.sherpa.test.ci".into())
        );
    }

    #[test]
    fn resolve_uses_disposable_when_test_mode_on_without_explicit() {
        let got = resolve_identity_override(true, None, || "com.zgotsch.sherpa.test.42".into());
        assert_eq!(got.as_deref(), Some("com.zgotsch.sherpa.test.42"));
    }

    #[test]
    fn production_identities_ignore_overrides_without_test_mode() {
        // CI runs this step with SHERPA_TEST_MODE unset and spoof overrides set.
        // Developers with SHERPA_TEST_MODE=1 locally skip the env assertion.
        if enabled() {
            return;
        }
        assert_eq!(
            tray_id_override(),
            None,
            "SHERPA_TRAY_ID must be ignored when test mode is off"
        );
        assert_eq!(
            keychain_service_override(),
            None,
            "SHERPA_KEYCHAIN_SERVICE must be ignored when test mode is off"
        );
        assert_eq!(
            crate::secrets::keychain_service(),
            crate::secrets::KEYCHAIN_SERVICE
        );
        assert_eq!(crate::tray::resolved_tray_id(), "com.zgotsch.sherpa");
        // Path policy: SHERPA_STATE_DB must not redirect production.
        let home = std::path::PathBuf::from("/tmp/sherpa-home-fixture");
        let prod = crate::store::resolve_state_db_path(false, Some("/tmp/evil-state.db"), 1, &home);
        assert_eq!(
            prod,
            home.join("Library/Application Support/com.zgotsch.sherpa/sherpa.db")
        );
    }
}
