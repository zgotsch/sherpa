//! Frontmost-app allowlist for capture gating.

/// A coding app we are willing to image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowedApp {
    pub display_name: &'static str,
    pub bundle_id: &'static str,
}

/// MVP allowlist. Bundle IDs confirmed on Bespoke where installed.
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
