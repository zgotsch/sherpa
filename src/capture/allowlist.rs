//! Frontmost-app allowlist for capture gating.

/// A coding app we are willing to image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllowedApp {
    pub display_name: &'static str,
    /// Bundle ID placeholders — confirm on Zach's machines before phase 2 hardens.
    pub bundle_id: &'static str,
}

/// MVP allowlist: VS Code, Zed, Cursor / Grok builds.
pub fn default_allowlist() -> &'static [AllowedApp] {
    &[
        AllowedApp {
            display_name: "VS Code",
            bundle_id: "com.microsoft.VSCode",
        },
        AllowedApp {
            display_name: "Zed",
            bundle_id: "dev.zed.Zed",
        },
        AllowedApp {
            display_name: "Cursor",
            // Placeholder; Cursor ships under a ToDesktop-style id on many Macs.
            bundle_id: "com.todesktop.230313mzl4w4u92",
        },
        AllowedApp {
            display_name: "Grok",
            // Placeholder for the Cursor/Grok build until confirmed on-device.
            bundle_id: "ai.x.grok",
        },
    ]
}

pub fn is_allowed(bundle_id: &str) -> Option<&'static AllowedApp> {
    default_allowlist()
        .iter()
        .find(|app| app.bundle_id.eq_ignore_ascii_case(bundle_id))
}
