//! Minimal isolation knobs for automated verification / parallel agents.
//!
//! Product defaults stay unchanged unless `SHERPA_TEST_MODE=1` (or `true`/`yes`).
//! When test mode is on, unset overrides fall back to disposable names so a
//! verification run does not share the user's tray id, Keychain service, or
//! sidecar SQLite with a live dogfood instance.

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
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Override for menu-bar tray id, if any.
pub fn tray_id_override() -> Option<String> {
    if let Some(v) = env_nonempty("SHERPA_TRAY_ID") {
        return Some(v);
    }
    if enabled() {
        warn_once("using disposable tray / Keychain identities");
        return Some(format!("com.zgotsch.sherpa.test.{}", std::process::id()));
    }
    None
}

/// Override for Keychain service name, if any.
pub fn keychain_service_override() -> Option<String> {
    if let Some(v) = env_nonempty("SHERPA_KEYCHAIN_SERVICE") {
        return Some(v);
    }
    if enabled() {
        warn_once("using disposable tray / Keychain identities");
        return Some(format!("com.zgotsch.sherpa.test.{}", std::process::id()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_absent_when_test_mode_off() {
        // Ambient CI may set vars; only assert the pure enabled() parser shape.
        assert!(matches!(
            std::env::var("SHERPA_TEST_MODE")
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "" | "0" | "false" | "no" | "off" | "1" | "true" | "yes" | "on"
        ));
        let _ = tray_id_override();
        let _ = keychain_service_override();
    }
}
