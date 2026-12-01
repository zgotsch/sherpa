//! Attention highlighting: normalized regions + screen mapping.
//!
//! Regions are relative to the captured window/image (origin top-left, 0–1).
//! The coach maps them onto desktop points so a Rune overlay can ring the target.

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

/// Axis-aligned rect in global desktop points (origin: top-left of primary display).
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
}

/// How long a highlight stays visible unless replaced.
pub const ATTENTION_TTL: std::time::Duration = std::time::Duration::from_secs(4);

#[cfg(test)]
mod tests {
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
}
