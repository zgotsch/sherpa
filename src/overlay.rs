//! Transient attention overlay: a click-through ring over a screen region.
//!
//! Features: F9 (attention highlight).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rune::{
    Color, Cx, DisplayTarget, El, KeyPolicy, NativeDisplayId, OverlayHandle, OverlayInput,
    OverlayLevel, OverlayOptions, OverlayPlacement, OverlaySpec, el,
};

use crate::attention::{ATTENTION_TTL, OverlayTarget, ScreenRect, active_displays};
use crate::ui::State;

#[derive(Debug, Clone, Copy, Default)]
pub struct AttentionOverlayState {
    pub active: bool,
}

fn attention_view(s: &AttentionOverlayState, _: &mut Cx<AttentionOverlayState>) -> El {
    if !s.active {
        return el().w_full().h_full();
    }
    // Transparent fill so only the ring reads; clicks pass through (OverlayInput::None).
    let ring = Color::p3a(1.0, 0.82, 0.18, 0.95);
    let glow = Color::p3a(1.0, 0.82, 0.18, 0.28);
    el()
        .w_full()
        .h_full()
        .child(
            el()
                .w_full()
                .h_full()
                .radius(14.0)
                .border(10.0, glow),
        )
        .child(
            el()
                .w_full()
                .h_full()
                .radius(12.0)
                .border(3.0, ring),
        )
}

/// Owns the Rune overlay handle and a generation counter so late hide timers stay harmless.
#[derive(Clone)]
pub struct AttentionOverlay {
    handle: OverlayHandle<AttentionOverlayState>,
    generation: Arc<AtomicU64>,
}

impl AttentionOverlay {
    pub fn attach(app: &mut rune::App<State>) -> Self {
        let spec = OverlaySpec::new("Sherpa attention", (160.0, 120.0), attention_view).options(
            OverlayOptions {
                placement: Some(OverlayPlacement::Rect {
                    x: -10_000.0,
                    y: -10_000.0,
                    width: 160.0,
                    height: 120.0,
                }),
                display: DisplayTarget::Primary,
                level: OverlayLevel::AboveOverlays,
                exclude_from_capture: true,
                keys: KeyPolicy::None,
                input: OverlayInput::None,
                prewarm: true,
                ..Default::default()
            },
        );
        // Floating + high enough to sit above most chrome without stealing focus.
        let spec = spec.macos_level(27);
        let handle = app.overlay(spec, AttentionOverlayState { active: false });
        Self {
            handle,
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.handle.update(|s, _| s.active = false);
        self.handle.hide();
    }

    /// Show a ring over `rect` (global desktop points, top-left of primary, Y down)
    /// for [`ATTENTION_TTL`]. Targets the display that owns most of the rect so Rune
    /// places with display-local coords and the correct backing scale.
    pub fn highlight(&self, rect: ScreenRect) {
        let padded = rect.padded(10.0);
        let target = OverlayTarget::for_global_rect(padded, &active_displays());
        let (x, y, width, height) = target.local_rect.as_overlay_placement();
        let ticket = self.generation.fetch_add(1, Ordering::SeqCst) + 1;

        let display = match target.display_id {
            Some(id) => DisplayTarget::Native(NativeDisplayId::MacOS(id)),
            None => DisplayTarget::Primary,
        };
        self.handle.set_display(display);
        self.handle.set_placement(Some(OverlayPlacement::Rect {
            x,
            y,
            width,
            height,
        }));
        self.handle.update(|s, _| s.active = true);
        self.handle.fade_in(Duration::from_millis(120));

        let handle = self.handle.clone();
        let generation = Arc::clone(&self.generation);
        std::thread::spawn(move || {
            std::thread::sleep(ATTENTION_TTL);
            if generation.load(Ordering::SeqCst) != ticket {
                return;
            }
            handle.update(|s, _| s.active = false);
            handle.fade_out(Duration::from_millis(180));
        });
    }
}
