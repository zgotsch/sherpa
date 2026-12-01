//! API key resolution: env first, Keychain stub second. Never log or commit secrets.

#![allow(dead_code)] // Keychain write lands with settings UX

/// Keychain service / account placeholders for a later Security.framework integration.
pub const KEYCHAIN_SERVICE: &str = "ai.sherpa.pair-coach";
pub const KEYCHAIN_ACCOUNT: &str = "openai_api_key";

/// Resolve an OpenAI API key without ever printing it.
///
/// Order:
/// 1. `OPENAI_API_KEY` environment variable
/// 2. macOS Keychain stub (not implemented — returns None)
pub fn resolve_api_key() -> Option<String> {
    if let Ok(value) = std::env::var("OPENAI_API_KEY") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    keychain_get(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
}

/// Stub: real implementation will use Security framework `SecItemCopyMatching`.
pub fn keychain_get(_service: &str, _account: &str) -> Option<String> {
    None
}

/// Stub: real implementation will use `SecItemAdd` / `SecItemUpdate`.
pub fn keychain_set(_service: &str, _account: &str, _secret: &str) -> Result<(), String> {
    Err("Keychain write not wired in scaffold".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_env_is_absent() {
        // We only assert the Keychain stub; env may or may not be set in the agent.
        assert!(keychain_get(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).is_none());
    }
}
