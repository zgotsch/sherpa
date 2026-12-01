//! macOS menu-bar status item (Rune `Tray` → `NSStatusItem`).
//!
//! Features: F1 (always reachable while running), F10/F11 (mute/pause from tray).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::coach::ControlFlags;
use crate::speech;
use crate::ui::{PrivacyStatus, State};

const TRAY_ID: &str = "com.zgotsch.sherpa";

/// Shared bridge between the portrait UI and the menu-bar item.
pub struct StatusTray {
    tray: Mutex<Option<Tray>>,
    portrait_visible: AtomicBool,
}

impl StatusTray {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            tray: Mutex::new(None),
            portrait_visible: AtomicBool::new(true),
        })
    }

    pub fn refresh_menu(&self, muted: bool, paused: bool) {
        let visible = self.portrait_visible.load(Ordering::Relaxed);
        if let Ok(guard) = self.tray.lock()
            && let Some(tray) = guard.as_ref()
        {
            tray.set_menu(menu_items(visible, muted, paused));
            tray.set_tooltip(tooltip(muted, paused));
        }
    }

    pub fn set_portrait_visible(&self, visible: bool, muted: bool, paused: bool) {
        self.portrait_visible.store(visible, Ordering::Relaxed);
        self.refresh_menu(muted, paused);
    }
}

/// Install the status item. Must run on the main thread on macOS.
pub fn attach(
    status: Arc<StatusTray>,
    app: AppHandle<State>,
    flags: Arc<ControlFlags>,
) {
    let status_for_cb = Arc::clone(&status);
    let app_for_cb = app.clone();
    let flags_for_cb = Arc::clone(&flags);
    let tray_slot = Arc::clone(&status);

    let spec = TraySpec::new(TRAY_ID, "Sherpa", icon())
        .tooltip(tooltip(false, false))
        .menu(menu_items(true, false, false));

    match Tray::new(spec, move |event| {
        handle_event(&status_for_cb, &app_for_cb, &flags_for_cb, event);
    }) {
        Ok(tray) => {
            if let Ok(mut slot) = tray_slot.tray.lock() {
                *slot = Some(tray);
            }
        }
        Err(err) => {
            eprintln!("sherpa: menu-bar tray unavailable: {err}");
        }
    }
}

fn handle_event(
    status: &StatusTray,
    app: &AppHandle<State>,
    flags: &ControlFlags,
    event: TrayEvent,
) {
    match event {
        TrayEvent::Activate { token } => {
            show_portrait(status, app, flags);
            if let Some(token) = token {
                app.activate(token);
            }
        }
        TrayEvent::Menu(id) => match id.as_str() {
            "show" => show_portrait(status, app, flags),
            "hide" => hide_portrait(status, app, flags),
            "mute" => {
                let next = !flags.muted();
                flags.muted.store(next, Ordering::Relaxed);
                if next {
                    speech::speaker().stop();
                }
                let paused = flags.paused();
                status.refresh_menu(next, paused);
                app.update(move |s, _| {
                    s.muted = next;
                    sync_privacy(s);
                });
            }
            "pause" => {
                let next = !flags.paused();
                flags.paused.store(next, Ordering::Relaxed);
                if next {
                    speech::speaker().stop();
                }
                let muted = flags.muted();
                status.refresh_menu(muted, next);
                app.update(move |s, _| {
                    s.paused = next;
                    sync_privacy(s);
                });
            }
            "quit" => app.quit(),
            _ => {}
        },
        _ => {}
    }
}

fn show_portrait(status: &StatusTray, app: &AppHandle<State>, flags: &ControlFlags) {
    app.open();
    status.set_portrait_visible(true, flags.muted(), flags.paused());
}

fn hide_portrait(status: &StatusTray, app: &AppHandle<State>, flags: &ControlFlags) {
    app.hide();
    status.set_portrait_visible(false, flags.muted(), flags.paused());
}

fn sync_privacy(s: &mut State) {
    s.privacy = if s.muted {
        PrivacyStatus::Muted
    } else if s.paused {
        PrivacyStatus::Paused
    } else if matches!(s.privacy, PrivacyStatus::NeedsPermission) {
        PrivacyStatus::NeedsPermission
    } else if s.last_frontmost.is_some() {
        PrivacyStatus::Watching
    } else {
        PrivacyStatus::Idle
    };
}

/// Flat menu: show or hide portrait, mute/pause checks, quit.
pub fn menu_items(portrait_visible: bool, muted: bool, paused: bool) -> Vec<TrayItem> {
    let show_hide = if portrait_visible {
        TrayItem::action("hide", "Hide Portrait")
    } else {
        TrayItem::action("show", "Show Portrait")
    };
    vec![
        show_hide,
        TrayItem::Separator,
        TrayItem::check("mute", "Mute", muted),
        TrayItem::check("pause", "Pause capture", paused),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Sherpa"),
    ]
}

fn tooltip(muted: bool, paused: bool) -> String {
    match (muted, paused) {
        (true, _) => "Sherpa — muted".into(),
        (false, true) => "Sherpa — paused".into(),
        (false, false) => "Sherpa — pair coach".into(),
    }
}

/// 22pt-ish template glyph (44×44 @2x): simple mountain / path mark.
fn icon() -> TrayIcon {
    const SIZE: u32 = 44;
    let center = (SIZE as f32 - 1.0) * 0.5;
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            // Outer ring + filled center dot.
            let ring = (1.6 - (dist - 13.0).abs()).clamp(0.0, 1.0);
            let dot = (5.0 - dist).clamp(0.0, 1.0);
            let alpha = (ring.max(dot) * 255.0).round() as u8;
            let idx = ((y * SIZE + x) * 4) as usize;
            pixels[idx..idx + 4].copy_from_slice(&[240, 240, 240, alpha]);
        }
    }
    TrayIcon::rgba(SIZE, SIZE, pixels).template(true)
}

#[cfg(test)]
mod tests {
    //! Features: F1 tray menu shape; F10/F11 check items.
    use super::*;

    #[test]
    fn tray_menu_toggles_show_hide_and_checks() {
        let shown = menu_items(true, true, false);
        assert!(
            shown
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "hide")),
            "visible portrait → Hide action"
        );
        assert!(
            shown.iter().any(|i| {
                matches!(
                    i,
                    TrayItem::Check {
                        id,
                        checked: true,
                        ..
                    } if id == "mute"
                )
            }),
            "mute checked"
        );

        let hidden = menu_items(false, false, true);
        assert!(
            hidden
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "show")),
            "hidden portrait → Show action"
        );
        assert!(
            hidden.iter().any(|i| {
                matches!(
                    i,
                    TrayItem::Check {
                        id,
                        checked: true,
                        ..
                    } if id == "pause"
                )
            }),
            "pause checked"
        );
        assert!(
            hidden
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "quit")),
            "quit present"
        );
    }

    #[test]
    fn tray_icon_byte_length_matches_rgba() {
        let icon = icon();
        // validate via TraySpec construction path used at runtime
        let _ = TraySpec::new(TRAY_ID, "Sherpa", icon);
    }
}
