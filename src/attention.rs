//! Attention highlighting: normalized regions + multi-monitor screen mapping.
//!
//! Features: F9 (attention highlight).
//!
//! Regions are relative to the captured window/image (origin top-left, 0–1).
//! Capture backends report window bounds in Quartz global space (origin bottom-left
//! of the primary display). We convert to Rune desktop points (origin top-left of
//! primary, Y down) — the same space `OverlayPlacement::Rect` on
//! `DisplayTarget::Primary` uses on macOS, and then optionally re-target a specific
//! display with display-local coords for correct backing scale.

use serde::{Deserialize, Serialize};

/// Normalized rect inside the captured window. Origin is top-left; axes increase
/// right/down. Values are clamped into `[0, 1]` on construction / parse.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AttentionRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl AttentionRegion {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Option<Self> {
        if ![x, y, w, h].iter().all(|v| v.is_finite()) {
            return None;
        }
        let x = x.clamp(0.0, 1.0);
        let y = y.clamp(0.0, 1.0);
        let w = w.clamp(0.0, 1.0 - x);
        let h = h.clamp(0.0, 1.0 - y);
        if w < 0.02 || h < 0.02 {
            return None;
        }
        Some(Self { x, y, w, h })
    }

    pub fn from_json_value(value: &serde_json::Value) -> Option<Self> {
        let obj = value.as_object()?;
        let x = obj.get("x")?.as_f64()? as f32;
        let y = obj.get("y")?.as_f64()? as f32;
        let w = obj
            .get("w")
            .or_else(|| obj.get("width"))?
            .as_f64()? as f32;
        let h = obj
            .get("h")
            .or_else(|| obj.get("height"))?
            .as_f64()? as f32;
        Self::new(x, y, w, h)
    }

    /// Map this normalized region onto a window's desktop bounds (top-left origin).
    pub fn on_window(self, window: ScreenRect) -> ScreenRect {
        ScreenRect {
            x: window.x + self.x * window.width,
            y: window.y + self.y * window.height,
            width: self.w * window.width,
            height: self.h * window.height,
        }
    }
}

/// Axis-aligned rect in global desktop points (origin: top-left of primary display, Y down).
///
/// Matches Rune macOS `OverlayPlacement::Rect` on [`rune::DisplayTarget::Primary`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ScreenRect {
    pub fn padded(self, pad: f32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            width: (self.width + 2.0 * pad).max(1.0),
            height: (self.height + 2.0 * pad).max(1.0),
        }
    }

    pub fn as_overlay_placement(self) -> (f32, f32, f32, f32) {
        (self.x, self.y, self.width.max(1.0), self.height.max(1.0))
    }

    pub fn center(self) -> (f32, f32) {
        (
            self.x + self.width * 0.5,
            self.y + self.height * 0.5,
        )
    }

    pub fn contains_point(self, px: f32, py: f32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x + self.width
            && py < self.y + self.height
    }

    /// Area of intersection with `other` (0 when disjoint).
    pub fn intersection_area(self, other: Self) -> f32 {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.width).min(other.x + other.width);
        let y1 = (self.y + self.height).min(other.y + other.height);
        let w = (x1 - x0).max(0.0);
        let h = (y1 - y0).max(0.0);
        w * h
    }

    /// Express `self` in coordinates relative to `display`'s top-left.
    pub fn relative_to(self, display: Self) -> Self {
        Self {
            x: self.x - display.x,
            y: self.y - display.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Quartz / CoreGraphics global rect: origin is the **bottom-left** of the primary
/// display, Y increases up. `kCGWindowBounds` and `SCWindow.frame` use this space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuartzRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl QuartzRect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Option<Self> {
        if ![x, y, width, height].iter().all(|v| v.is_finite()) {
            return None;
        }
        if width <= 1.0 || height <= 1.0 {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Convert to top-left-origin desktop points using the primary display's height.
    ///
    /// Works for windows on any monitor: secondary displays above primary yield
    /// negative `y`; displays to the right keep `x > primary_width`.
    pub fn to_desktop(self, primary_height: f32) -> ScreenRect {
        ScreenRect {
            x: self.x,
            y: primary_height - self.y - self.height,
            width: self.width,
            height: self.height,
        }
    }
}

/// One connected display in both Quartz and desktop spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayInfo {
    pub id: u32,
    pub is_main: bool,
    /// Quartz global bounds (bottom-left origin).
    pub quartz: QuartzRect,
    /// Desktop global bounds (top-left of primary, Y down).
    pub desktop: ScreenRect,
}

impl DisplayInfo {
    pub fn from_quartz(id: u32, is_main: bool, quartz: QuartzRect, primary_height: f32) -> Self {
        Self {
            id,
            is_main,
            quartz,
            desktop: quartz.to_desktop(primary_height),
        }
    }
}

/// Pick the display that best owns `rect` (max intersection; ties → contains center → main).
pub fn display_for_rect(displays: &[DisplayInfo], rect: ScreenRect) -> Option<&DisplayInfo> {
    if displays.is_empty() {
        return None;
    }
    let (cx, cy) = rect.center();
    let mut best: Option<(&DisplayInfo, f32, bool)> = None;
    for d in displays {
        let area = rect.intersection_area(d.desktop);
        let contains = d.desktop.contains_point(cx, cy);
        match best {
            None => best = Some((d, area, contains)),
            Some((_, best_area, best_contains)) => {
                let better = area > best_area + 1.0
                    || ((area - best_area).abs() <= 1.0 && contains && !best_contains)
                    || ((area - best_area).abs() <= 1.0
                        && contains == best_contains
                        && d.is_main);
                if better {
                    best = Some((d, area, contains));
                }
            }
        }
    }
    best.map(|(d, _, _)| d)
}

/// Where to place the attention overlay for a desktop-space highlight rect.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayTarget {
    pub display_id: Option<u32>,
    /// Coordinates for `OverlayPlacement::Rect` on the chosen display target:
    /// display-local when `display_id` is set, else global desktop (Primary).
    pub local_rect: ScreenRect,
}

impl OverlayTarget {
    /// Prefer the display that owns most of `global`, with display-local coords.
    /// Falls back to Primary + global coords when no display catalog is available.
    pub fn for_global_rect(global: ScreenRect, displays: &[DisplayInfo]) -> Self {
        if let Some(display) = display_for_rect(displays, global) {
            Self {
                display_id: Some(display.id),
                local_rect: global.relative_to(display.desktop),
            }
        } else {
            Self {
                display_id: None,
                local_rect: global,
            }
        }
    }
}

/// How long a highlight stays visible unless replaced.
pub const ATTENTION_TTL: std::time::Duration = std::time::Duration::from_secs(4);

/// Live display catalog from CoreGraphics (macOS).
#[cfg(target_os = "macos")]
pub fn active_displays() -> Vec<DisplayInfo> {
    use core_graphics::display::CGDisplay;

    let primary_height = CGDisplay::main().bounds().size.height as f32;
    let ids = CGDisplay::active_displays().unwrap_or_default();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let display = CGDisplay::new(id);
        let b = display.bounds();
        let Some(quartz) = QuartzRect::new(
            b.origin.x as f32,
            b.origin.y as f32,
            b.size.width as f32,
            b.size.height as f32,
        ) else {
            continue;
        };
        out.push(DisplayInfo::from_quartz(
            id,
            display.is_main(),
            quartz,
            primary_height,
        ));
    }
    out
}

#[cfg(not(target_os = "macos"))]
pub fn active_displays() -> Vec<DisplayInfo> {
    Vec::new()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    //! Features: F9 (attention highlight + multi-monitor mapping).
    use super::*;

    #[test]
    fn rejects_tiny_or_oob_regions() {
        assert!(AttentionRegion::new(0.1, 0.1, 0.005, 0.2).is_none());
        let Some(r) = AttentionRegion::new(0.95, 0.1, 0.2, 0.2) else {
            panic!("clamped region should be Some");
        };
        assert!((r.w - 0.05).abs() < 1e-5);
    }

    #[test]
    fn maps_onto_window_bounds() {
        let Some(region) = AttentionRegion::new(0.25, 0.5, 0.5, 0.25) else {
            panic!("valid region");
        };
        let screen = region.on_window(ScreenRect {
            x: 100.0,
            y: 200.0,
            width: 400.0,
            height: 800.0,
        });
        assert!((screen.x - 200.0).abs() < 1e-3);
        assert!((screen.y - 600.0).abs() < 1e-3);
        assert!((screen.width - 200.0).abs() < 1e-3);
        assert!((screen.height - 200.0).abs() < 1e-3);
    }

    #[test]
    fn f9_quartz_to_desktop_on_primary() {
        let primary_h = 982.0;
        // Window sitting on primary: Quartz bottom-left (100, 200), size 400×300.
        let q = QuartzRect::new(100.0, 200.0, 400.0, 300.0).expect("valid");
        let d = q.to_desktop(primary_h);
        assert!((d.x - 100.0).abs() < 1e-3);
        assert!((d.y - (982.0 - 200.0 - 300.0)).abs() < 1e-3);
        assert!((d.width - 400.0).abs() < 1e-3);
        assert!((d.height - 300.0).abs() < 1e-3);
    }

    #[test]
    fn f9_quartz_to_desktop_secondary_above_primary() {
        let primary_h = 1000.0;
        // Secondary sits above primary: Quartz origin (0, 1000), 1920×1080.
        // Window near bottom of secondary: Quartz y=1050, h=800 → extends above.
        let q = QuartzRect::new(120.0, 1050.0, 800.0, 600.0).expect("valid");
        let d = q.to_desktop(primary_h);
        assert!((d.x - 120.0).abs() < 1e-3);
        // Top-left Y is negative (above primary top).
        assert!((d.y - (1000.0 - 1050.0 - 600.0)).abs() < 1e-3);
        assert!(d.y < 0.0);
    }

    #[test]
    fn f9_quartz_to_desktop_secondary_left_of_primary() {
        let primary_h = 1080.0;
        // Secondary to the left: Quartz x=-1920.
        let q = QuartzRect::new(-1800.0, 100.0, 700.0, 500.0).expect("valid");
        let d = q.to_desktop(primary_h);
        assert!(d.x < 0.0);
        assert!((d.x + 1800.0).abs() < 1e-3);
        assert!((d.y - (1080.0 - 100.0 - 500.0)).abs() < 1e-3);
    }

    fn dual_horizontal() -> Vec<DisplayInfo> {
        // Bottoms aligned in Quartz (y=0). Shorter secondary sits below primary top
        // after flip: desktop.y = primary_h - quartz_h.
        let primary_h = 1080.0;
        let main_q = QuartzRect::new(0.0, 0.0, 1920.0, 1080.0).expect("main");
        let right_q = QuartzRect::new(1920.0, 0.0, 1512.0, 982.0).expect("right");
        vec![
            DisplayInfo::from_quartz(1, true, main_q, primary_h),
            DisplayInfo::from_quartz(2, false, right_q, primary_h),
        ]
    }

    #[test]
    fn f9_display_catalog_secondary_desktop_origin() {
        let displays = dual_horizontal();
        assert!((displays[0].desktop.y - 0.0).abs() < 1e-3);
        // 1080 - 982 = 98 top inset when bottoms align.
        assert!((displays[1].desktop.x - 1920.0).abs() < 1e-3);
        assert!((displays[1].desktop.y - 98.0).abs() < 1e-3);
    }

    #[test]
    fn f9_display_for_rect_picks_secondary() {
        let displays = dual_horizontal();
        let on_right = ScreenRect {
            x: 2000.0,
            y: 120.0,
            width: 400.0,
            height: 300.0,
        };
        let d = display_for_rect(&displays, on_right).expect("display");
        assert_eq!(d.id, 2);
        assert!(!d.is_main);
    }

    #[test]
    fn f9_overlay_target_is_display_local_on_secondary() {
        let displays = dual_horizontal();
        let global = ScreenRect {
            x: 2000.0,
            y: 150.0,
            width: 320.0,
            height: 200.0,
        };
        let target = OverlayTarget::for_global_rect(global, &displays);
        assert_eq!(target.display_id, Some(2));
        // Right display desktop origin = (1920, 98).
        assert!((target.local_rect.x - 80.0).abs() < 1e-3);
        assert!((target.local_rect.y - 52.0).abs() < 1e-3);
    }

    #[test]
    fn f9_overlay_target_falls_back_to_global_without_catalog() {
        let global = ScreenRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        let target = OverlayTarget::for_global_rect(global, &[]);
        assert!(target.display_id.is_none());
        assert_eq!(target.local_rect, global);
    }

    #[test]
    fn f9_attention_on_window_then_secondary_target() {
        let displays = dual_horizontal();
        // Window fully on right display (desktop space; y ≥ 98).
        let window = ScreenRect {
            x: 2000.0,
            y: 120.0,
            width: 800.0,
            height: 600.0,
        };
        let region = AttentionRegion::new(0.1, 0.2, 0.3, 0.25).expect("region");
        let highlight = region.on_window(window);
        let target = OverlayTarget::for_global_rect(highlight, &displays);
        assert_eq!(target.display_id, Some(2));
        let expected = highlight.relative_to(displays[1].desktop);
        assert!((target.local_rect.x - expected.x).abs() < 1e-3);
        assert!((target.local_rect.y - expected.y).abs() < 1e-3);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn f9_active_displays_includes_main() {
        let displays = active_displays();
        assert!(
            !displays.is_empty(),
            "CGDisplay::active_displays should report at least the main display"
        );
        assert!(
            displays.iter().any(|d| d.is_main),
            "catalog must mark a main display"
        );
        let main = displays.iter().find(|d| d.is_main).expect("main");
        assert!((main.desktop.x - 0.0).abs() < 1e-3);
        assert!((main.desktop.y - 0.0).abs() < 1e-3);
        assert!(main.desktop.width > 1.0);
        assert!(main.desktop.height > 1.0);
        // Round-trip: Quartz→desktop→relative_to main is identity for a rect on main.
        let sample = ScreenRect {
            x: 40.0,
            y: 60.0,
            width: 120.0,
            height: 80.0,
        };
        let target = OverlayTarget::for_global_rect(sample, &displays);
        assert_eq!(target.display_id, Some(main.id));
        assert!((target.local_rect.x - sample.x).abs() < 1e-3);
        assert!((target.local_rect.y - sample.y).abs() < 1e-3);
    }
}
