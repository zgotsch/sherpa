//! Sherpa visual tokens from `design/theme.json` (authored in `design/scene/v.css`).
//!
//! All UI colours and type styles go through this module. Do not call
//! `rune::tok::theme`, `rune::tok::accent`, or `rune::tok::type_::*`.

use std::sync::OnceLock;

use rune::{Color, TextStyle, Theme, oklch};

/// `AppSpec::fonts` — Inter + IBM Plex Mono (bundled under `assets/fonts/`).
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
];

/// `AppSpec::families`: (sans, mono).
pub const FAMILIES: (&str, &str) = ("Inter", "IBM Plex Mono");

const THEME_JSON: &str = include_str!("../design/theme.json");
const FEATURES: &str = "'cv01' 1, 'ss03' 1";

/// Resolved Sherpa palette for one appearance (sRGB-authored, matches CSS).
/// Soft / press roles are part of the full token map for PR2–PR3 surfaces.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Colors {
    pub bg: Color,
    pub panel: Color,
    pub hover: Color,
    pub hair: Color,
    pub hair2: Color,
    pub t1: Color,
    pub t2: Color,
    pub t3: Color,
    pub you: Color,
    pub you_soft: Color,
    pub sherpa: Color,
    pub sherpa_soft: Color,
    pub sherpa_ring: Color,
    pub error: Color,
    pub error_soft: Color,
    // Compat aliases used while surfaces migrate off Rune tok field names.
    pub text: Color,
    pub text_secondary: Color,
    pub card: Color,
    pub card_border: Color,
    pub separator: Color,
    pub control_track: Color,
    pub press: Color,
}

fn load(dark: bool) -> Colors {
    let raw = Theme::from_json(THEME_JSON, dark).unwrap_or_else(|e| panic!("sherpa theme: {e}"));
    let c = |name: &str| raw.color(name);
    let bg = c("bg");
    let panel = c("panel");
    let hover = c("hover");
    let hair = c("hair");
    let hair2 = c("hair2");
    let t1 = c("t1");
    let t2 = c("t2");
    let t3 = c("t3");
    Colors {
        bg,
        panel,
        hover,
        hair,
        hair2,
        t1,
        t2,
        t3,
        you: c("you"),
        you_soft: c("you_soft"),
        sherpa: c("sherpa"),
        sherpa_soft: c("sherpa_soft"),
        sherpa_ring: c("sherpa_ring"),
        error: c("error"),
        error_soft: c("error_soft"),
        text: t1,
        text_secondary: t2,
        card: panel,
        card_border: hair,
        separator: hair,
        control_track: hover,
        press: hair,
    }
}

/// Palette for the current appearance.
pub fn get(dark: bool) -> Colors {
    static DARK: OnceLock<Colors> = OnceLock::new();
    static LIGHT: OnceLock<Colors> = OnceLock::new();
    if dark {
        *DARK.get_or_init(|| load(true))
    } else {
        *LIGHT.get_or_init(|| load(false))
    }
}

/// Type scale from the r3 mock (Inter + mono). Prefer these over `tok::type_`.
#[allow(dead_code)] // ROW/MONO land on portrait polish (PR2).
pub mod ty {
    use super::{FEATURES, TextStyle};

    /// Title / emphasis names — 13 / 500.
    pub const TITLE: TextStyle = TextStyle::new(13.0, 500.0).features(FEATURES);
    /// Open-comment / body — 13 / 400 / lh ≈ 1.45.
    pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(18.85).features(FEATURES);
    /// Thread one-liners — 12.5 / 400.
    pub const ROW: TextStyle = TextStyle::new(12.5, 400.0).features(FEATURES);
    /// Meta / status / help — 12 / 400.
    pub const META: TextStyle = TextStyle::new(12.0, 400.0).features(FEATURES);
    /// Mistake / Edit tags — mock `.p-tag` is 11.5 Inter (sans), not mono.
    pub const TAG: TextStyle = TextStyle::new(11.5, 400.0).features(FEATURES);
    /// Line refs, diff, inline code — 11.5 mono.
    pub const MONO: TextStyle = TextStyle::new(11.5, 400.0).mono();
    /// Key chips — 10.5 mono.
    pub const KBD: TextStyle = TextStyle::new(10.5, 400.0).mono();
    /// Composer hold / release hints — mock `.p-hold` is 11px.
    pub const HOLD: TextStyle = TextStyle::new(11.0, 400.0).features(FEATURES);
}

/// macOS traffic-light colours for fidelity chrome (Stageshow stills paint these
/// into the window bitmap; headless snaps do not get real OS lights).
pub fn traffic_light_colors() -> (Color, Color, Color) {
    // Approximate native macOS traffic-light sRGB (#FF5F57 / #FEBC2E / #28C840).
    (
        oklch(0.705, 0.187, 29.0),
        oklch(0.84, 0.145, 85.0),
        oklch(0.76, 0.175, 142.0),
    )
}

/// When set (`1`/`true`), draw Stageshow traffic lights into the custom titlebar
/// so mock|real sheets show title after lights (headless OS chrome is absent).
pub fn fidelity_chrome() -> bool {
    matches!(
        std::env::var("SHERPA_FIDELITY_CHROME")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_hex(c: Color, want: &str) {
        assert_eq!(c.hex().to_ascii_lowercase(), want.to_ascii_lowercase());
    }

    #[test]
    fn dark_tokens_match_v_css_hex() {
        let t = get(true);
        assert_hex(t.bg, "#0f1011ff");
        assert_hex(t.panel, "#141516ff");
        assert_hex(t.t1, "#e8e9ebff");
        assert_hex(t.t2, "#8b8f97ff");
        assert_hex(t.t3, "#80848cff");
        assert_hex(t.you, "#e3a94fff");
        assert_hex(t.sherpa, "#7c8cf2ff");
        assert_hex(t.sherpa_ring, "#3a4170ff");
        assert_hex(t.error, "#ff6b6bff");
        assert_ne!(t.error.hex().to_ascii_lowercase(), t.sherpa.hex().to_ascii_lowercase());
        assert_ne!(t.error.hex().to_ascii_lowercase(), t.you.hex().to_ascii_lowercase());
    }

    #[test]
    fn light_tokens_match_v_css_hex() {
        let t = get(false);
        assert_hex(t.bg, "#fcfcfdff");
        assert_hex(t.panel, "#f5f5f6ff");
        assert_hex(t.t1, "#1c1d20ff");
        assert_hex(t.t3, "#6a6e76ff");
        assert_hex(t.you, "#9a5e0aff");
        assert_hex(t.sherpa, "#4f5fd0ff");
        assert_hex(t.error, "#b42318ff");
        assert_ne!(t.error.hex().to_ascii_lowercase(), t.sherpa.hex().to_ascii_lowercase());
        assert_ne!(t.error.hex().to_ascii_lowercase(), t.you.hex().to_ascii_lowercase());
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
        let (l1, l2) = (a.luminance(), b.luminance());
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn error_tokens_keep_readable_contrast() {
        for dark in [true, false] {
            let t = get(dark);
            assert!(
                contrast_ratio(t.error, t.bg) >= 4.5,
                "error on bg dark={dark} ratio={}",
                contrast_ratio(t.error, t.bg)
            );
        }
    }

    #[test]
    fn type_scale_sizes() {
        assert!((ty::BODY.size - 13.0).abs() < f32::EPSILON);
        assert!((ty::BODY.weight - 400.0).abs() < f32::EPSILON);
        assert!((ty::BODY.line_height - 18.85).abs() < 0.01);
        assert!((ty::META.weight - 400.0).abs() < f32::EPSILON);
        assert!((ty::MONO.size - 11.5).abs() < f32::EPSILON);
        assert!((ty::KBD.size - 10.5).abs() < f32::EPSILON);
        assert!((ty::HOLD.size - 11.0).abs() < f32::EPSILON);
    }
}
