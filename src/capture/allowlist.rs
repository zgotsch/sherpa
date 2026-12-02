//! Frontmost-app allowlist for capture gating.
//!
//! Features: F5 (allowlist gate — no capture / no OpenAI off-list).
//!
//! **How a user sets it today:** edit [`default_allowlist`] in this file and rebuild.
//! There is no Settings UI / env override for the allowlist yet. Every capture path
//! must call [`is_allowed`] (or return `NotAllowlisted`) before imaging.

/// A coding app we are willing to image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowedApp {
    pub display_name: &'static str,
    pub bundle_id: &'static str,
}

/// MVP allowlist. Bundle IDs confirmed on Bespoke where installed.
///
/// User-facing config today = source edit + rebuild (see module docs).
pub fn default_allowlist() -> &'static [AllowedApp] {
    &[
        AllowedApp {
            display_name: "VS Code",
            bundle_id: "com.microsoft.VSCode",
        },
        AllowedApp {
            display_name: "VS Code Insiders",
            bundle_id: "com.microsoft.VSCodeInsiders",
        },
        AllowedApp {
            display_name: "Zed",
            bundle_id: "dev.zed.Zed",
        },
        AllowedApp {
            display_name: "Zed Preview",
            bundle_id: "dev.zed.Zed-Preview",
        },
        AllowedApp {
            // Classic Cursor ToDesktop id — also used by Grok Build on this Mac.
            display_name: "Cursor / Grok Build",
            bundle_id: "com.todesktop.230313mzl4w4u92",
        },
        AllowedApp {
            display_name: "Cursor",
            bundle_id: "com.anysphere.cursor",
        },
    ]
}

pub fn is_allowed(bundle_id: &str) -> Option<&'static AllowedApp> {
    default_allowlist()
        .iter()
        .find(|app| app.bundle_id.eq_ignore_ascii_case(bundle_id))
}

/// Display names for UI chrome.
pub fn allowlist_labels() -> Vec<&'static str> {
    default_allowlist()
        .iter()
        .map(|a| a.display_name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f5_known_editors_are_allowed_case_insensitive() {
        for id in [
            "dev.zed.Zed",
            "DEV.ZED.ZED",
            "com.microsoft.VSCode",
            "com.anysphere.cursor",
            "com.todesktop.230313mzl4w4u92",
        ] {
            assert!(
                is_allowed(id).is_some(),
                "expected {id} on allowlist"
            );
        }
    }

    #[test]
    fn f5_unknown_apps_are_rejected() {
        for id in ["com.apple.Safari", "com.spotify.client", ""] {
            assert!(is_allowed(id).is_none(), "expected {id} off allowlist");
        }
    }
}
