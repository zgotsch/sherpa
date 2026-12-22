//! OpenAI API key: macOS Keychain preferred, env fallback. Never log or commit secrets.

use std::path::PathBuf;

use rune::credentials::Credentials;

/// Product Keychain service — matches Sherpa.app bundle id.
/// Prefer [`keychain_service`] so test-mode Keychain isolation works.
pub const KEYCHAIN_SERVICE: &str = "com.zgotsch.sherpa";
pub const KEYCHAIN_ACCOUNT: &str = "openai_api_key";

/// Effective Keychain service (test-mode overrides only when `SHERPA_TEST_MODE` is on).
pub fn keychain_service() -> String {
    crate::test_mode::keychain_service_override().unwrap_or_else(|| KEYCHAIN_SERVICE.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeySource {
    Keychain,
    Env,
}

/// Load gitignored `.env` into the process env (never logs values).
///
/// Search order (first hit wins; existing process env vars are never overwritten):
/// 1. `cwd` and parents
/// 2. executable directory and parents (covers `dist/Sherpa.app/.../MacOS` → repo `.env`)
/// 3. `$HOME/projects/sherpa/.env` (documented dogfood path)
/// 4. `$HOME/Library/Application Support/com.zgotsch.sherpa/.env`
///
/// Packaged apps should still prefer Keychain; this unblocks `open dist/Sherpa.app`
/// when the key only lives in a local `.env`.
pub fn load_dotenv() {
    let Some(path) = find_dotenv() else {
        eprintln!("sherpa: no .env found (Keychain or OPENAI_API_KEY still work)");
        return;
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("sherpa: could not read {}", path.display());
        return;
    };
    apply_dotenv(&text);
    // Path only — never the secret.
    eprintln!("sherpa: loaded dotenv from {}", path.display());
}

fn find_dotenv() -> Option<PathBuf> {
    if let Ok(cwd) = std::env::current_dir()
        && let Some(found) = walk_for_dotenv(Some(cwd.as_path()), 8)
    {
        return Some(found);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(found) = walk_for_dotenv(exe.parent(), 10)
    {
        return Some(found);
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            "projects/sherpa/.env",
            "Library/Application Support/com.zgotsch.sherpa/.env",
        ] {
            let candidate = home.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn walk_for_dotenv(start: Option<&std::path::Path>, max_up: usize) -> Option<PathBuf> {
    let mut dir = start?.to_path_buf();
    for _ in 0..max_up {
        let candidate = dir.join(".env");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

fn apply_dotenv(text: &str) {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
        // SAFETY: single-threaded init before other threads read env; dotenv for local dogfood.
        unsafe { std::env::set_var(key, value) };
    }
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
    match Credentials::system().read(&keychain_service()) {
        Ok(Some(cred)) => !cred.secret().is_empty(),
        Ok(None) | Err(_) => false,
    }
}

/// Honest Access preview: last four of the saved key, or a mask. Never the full secret.
pub fn api_key_preview() -> String {
    match resolve_api_key() {
        Some(key) => mask_api_key(&key),
        None => "sk-…".into(),
    }
}

pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() >= 4 {
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        format!("sk-…{suffix}")
    } else {
        "sk-…".into()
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
    let cred = Credentials::system().read(&keychain_service()).ok()??;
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
        .write(&keychain_service(), KEYCHAIN_ACCOUNT, trimmed.as_bytes())
        .map_err(|e| e.to_string())
}

/// Remove the Keychain item (env fallback still works if set).
pub fn clear_api_key() -> Result<(), String> {
    Credentials::system()
        .delete(&keychain_service())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn dotenv_parser_sets_missing_keys_only() {
        // Isolate from the real process env for this key.
        let marker = "SHERPA_DOTENV_TEST_KEY";
        unsafe { std::env::remove_var(marker) };
        apply_dotenv("SHERPA_DOTENV_TEST_KEY=first\n# comment\nSHERPA_DOTENV_TEST_KEY=second\n");
        assert_eq!(std::env::var(marker).ok().as_deref(), Some("first"));
        apply_dotenv("SHERPA_DOTENV_TEST_KEY=third\n");
        assert_eq!(
            std::env::var(marker).ok().as_deref(),
            Some("first"),
            "existing env must win"
        );
        unsafe { std::env::remove_var(marker) };
    }

    #[test]
    fn mask_api_key_shows_suffix_or_honest_mask() {
        assert_eq!(mask_api_key("sk-live-abcd1234"), "sk-…1234");
        assert_eq!(mask_api_key("ab"), "sk-…");
        assert_ne!(mask_api_key("sk-real-key-zzzz"), "sk-…3f9a");
    }

    #[test]
    fn walk_for_dotenv_finds_nested_app_layout() {
        let tmp = std::env::temp_dir().join(format!("sherpa-dotenv-{}", std::process::id()));
        let macos = tmp
            .join("dist")
            .join("Sherpa.app")
            .join("Contents")
            .join("MacOS");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&macos).expect("mkdir");
        let env_path = tmp.join(".env");
        std::fs::write(&env_path, "SHERPA_DOTENV_WALK=1\n").expect("write");
        let found = walk_for_dotenv(Some(macos.as_path()), 10).expect("found");
        assert_eq!(found, env_path);
        let _ = std::fs::remove_dir_all(&tmp);
    }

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
