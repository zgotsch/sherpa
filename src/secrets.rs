//! OpenAI API key: macOS Keychain preferred, env fallback. Never log or commit secrets.

use rune::credentials::Credentials;

/// Keychain service — matches Sherpa.app bundle id so Keychain identity stays aligned.
pub const KEYCHAIN_SERVICE: &str = "com.zgotsch.sherpa";
pub const KEYCHAIN_ACCOUNT: &str = "openai_api_key";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeySource {
    Keychain,
    Env,
}

/// Where a resolved key came from (never includes the secret).
pub fn api_key_source() -> Option<ApiKeySource> {
    if keychain_has_key() {
        return Some(ApiKeySource::Keychain);
    }
    if env_has_key() {
        return Some(ApiKeySource::Env);
    }
    None
}

fn env_has_key() -> bool {
    std::env::var("OPENAI_API_KEY")
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

fn keychain_has_key() -> bool {
    match Credentials::system().read(KEYCHAIN_SERVICE) {
        Ok(Some(cred)) => !cred.secret().is_empty(),
        Ok(None) | Err(_) => false,
    }
}

/// Resolve an OpenAI API key without ever printing it.
///
/// Order (prefer Keychain for daily `.app` use):
/// 1. macOS Keychain (`com.zgotsch.sherpa` / `openai_api_key`)
/// 2. `OPENAI_API_KEY` environment variable
pub fn resolve_api_key() -> Option<String> {
    if let Some(key) = keychain_get() {
        return Some(key);
    }
    if let Ok(value) = std::env::var("OPENAI_API_KEY") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

fn keychain_get() -> Option<String> {
    let cred = Credentials::system().read(KEYCHAIN_SERVICE).ok()??;
    let secret = cred.secret();
    if secret.is_empty() {
        return None;
    }
    let text = std::str::from_utf8(secret).ok()?.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

/// Persist the API key in Keychain. Replaces any previous item for this service.
pub fn save_api_key(secret: &str) -> Result<(), String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err("API key is empty".into());
    }
    Credentials::system()
        .write(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, trimmed.as_bytes())
        .map_err(|e| e.to_string())
}

/// Remove the Keychain item (env fallback still works if set).
pub fn clear_api_key() -> Result<(), String> {
    Credentials::system()
        .delete(KEYCHAIN_SERVICE)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips_without_logging_secret() {
        // In-memory store only — never touches the real Keychain (no prompts).
        let store = Credentials::memory();
        if let Err(err) = store.write(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, b"sk-test-not-real") {
            panic!("write failed: {err}");
        }
        let Some(got) = (match store.read(KEYCHAIN_SERVICE) {
            Ok(v) => v,
            Err(err) => panic!("read failed: {err}"),
        }) else {
            panic!("expected credential");
        };
        assert_eq!(got.account(), KEYCHAIN_ACCOUNT);
        assert_eq!(got.secret(), b"sk-test-not-real");
        let debug = format!("{got:?}");
        assert!(!debug.contains("sk-test"));
        if let Err(err) = store.delete(KEYCHAIN_SERVICE) {
            panic!("delete failed: {err}");
        }
        match store.read(KEYCHAIN_SERVICE) {
            Ok(None) => {}
            Ok(Some(_)) => panic!("expected deleted"),
            Err(err) => panic!("read after delete failed: {err}"),
        }
    }

    #[test]
    fn empty_secret_rejected() {
        assert!(save_api_key("   ").is_err());
    }
}
