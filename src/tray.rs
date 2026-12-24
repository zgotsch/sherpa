//! macOS menu-bar status item (Rune `Tray` → `NSStatusItem`).
//!
//! Features: F1 (always reachable while running), F11 (pause from tray).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::coach::ControlFlags;
use crate::settings::SettingsBridge;
use crate::speech;
use crate::ui::{PrivacyStatus, State};

const TRAY_ID: &str = "com.zgotsch.sherpa";

/// Effective tray id (production unless test mode supplies an override).
pub fn resolved_tray_id() -> String {
    crate::test_mode::tray_id_override().unwrap_or_else(|| TRAY_ID.to_string())
}

fn tray_id() -> String {
    resolved_tray_id()
}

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

    pub fn refresh_menu(&self, paused: bool) {
        let visible = self.portrait_visible.load(Ordering::Relaxed);
        if let Ok(guard) = self.tray.lock()
            && let Some(tray) = guard.as_ref()
        {
            tray.set_menu(menu_items(visible, paused));
            tray.set_tooltip(tooltip(paused));
        }
    }

    pub fn set_portrait_visible(&self, visible: bool, paused: bool) {
        self.portrait_visible.store(visible, Ordering::Relaxed);
        self.refresh_menu(paused);
    }
}

/// Install the status item. Must run on the main thread on macOS.
pub fn attach(
    status: Arc<StatusTray>,
    app: AppHandle<State>,
    flags: Arc<ControlFlags>,
    settings: SettingsBridge,
) {
    let status_for_cb = Arc::clone(&status);
    let app_for_cb = app.clone();
    let flags_for_cb = Arc::clone(&flags);
    let settings_for_cb = settings;
    let tray_slot = Arc::clone(&status);

    let spec = TraySpec::new(tray_id(), "Sherpa", icon())
        .tooltip(tooltip(false))
        .menu(menu_items(true, false));

    match Tray::new(spec, move |event| {
        handle_event(
            &status_for_cb,
            &app_for_cb,
            &flags_for_cb,
            &settings_for_cb,
            event,
        );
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
    settings: &SettingsBridge,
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
            "comment" => {
                let api_key_present = crate::secrets::api_key_source().is_some();
                let decision =
                    crate::coach::comment_now_ui_decision(flags.paused(), api_key_present);
                match decision {
                    crate::coach::CommentNowUiDecision::RefusePaused => {
                        app.update(|s, _| {
                            s.set_notice(crate::ui::ASK_PAUSED);
                        });
                    }
                    crate::coach::CommentNowUiDecision::OpenSettingsMissingKey => {
                        app.update(|s, _| {
                            s.api_key_present = false;
                            s.api_key_source = None;
                            s.set_notice(crate::ui::ASK_MISSING_KEY);
                        });
                        settings.open_apps_access();
                    }
                    crate::coach::CommentNowUiDecision::QueueForceSpeak => {
                        // Show the portrait so the person can Ask Sherpa. Empty
                        // tray Ask must not fire a blank force-speak.
                        app.update(|s, _| {
                            s.api_key_present = true;
                            s.clear_notice();
                        });
                    }
                }
                show_portrait(status, app, flags);
            }
            "settings" => {
                settings.open();
            }
            "pause" => {
                let next = !flags.paused();
                flags.paused.store(next, Ordering::Relaxed);
                if next {
                    crate::activity::set_input_paused(true);
                    crate::activity::discard_queued_live();
                }
                // Unpause leaves the HID gate closed until the decide loop discards.
                crate::activity::notify_control();
                if next {
                    speech::speaker().stop();
                }
                status.refresh_menu(next);
                app.update(move |s, _| {
                    s.paused = next;
                    sync_privacy(s);
                    if next {
                        // Tray pause must halt STT / Listening chrome, not only TTS.
                        crate::interactions::halt_in_flight_hold(&mut s.ix);
                    }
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
    status.set_portrait_visible(true, flags.paused());
}

fn hide_portrait(status: &StatusTray, app: &AppHandle<State>, flags: &ControlFlags) {
    app.update(|s, _| {
        // Hide resigns the window — stop any in-flight hold (no key-up).
        crate::interactions::halt_in_flight_hold(&mut s.ix);
    });
    app.hide();
    status.set_portrait_visible(false, flags.paused());
}

fn sync_privacy(s: &mut State) {
    s.privacy = if s.paused {
        PrivacyStatus::Paused
    } else if matches!(
        s.privacy,
        PrivacyStatus::NeedsPermission | PrivacyStatus::PermissionMismatch
    ) {
        s.privacy
    } else if s.last_frontmost.is_some() {
        PrivacyStatus::Watching
    } else {
        PrivacyStatus::Idle
    };
}

/// Flat menu: show/hide, Ask Sherpa, Settings, pause, quit.
pub fn menu_items(portrait_visible: bool, paused: bool) -> Vec<TrayItem> {
    let show_hide = if portrait_visible {
        TrayItem::action("hide", "Hide Sherpa")
    } else {
        TrayItem::action("show", "Show Sherpa")
    };
    vec![
        show_hide,
        TrayItem::action("comment", "Ask Sherpa"),
        TrayItem::action("settings", "Settings…"),
        TrayItem::Separator,
        TrayItem::check("pause", "Pause", paused),
        TrayItem::Separator,
        TrayItem::action("quit", "Quit Sherpa"),
    ]
}

fn tooltip(paused: bool) -> String {
    if paused {
        "Sherpa — paused".into()
    } else {
        "Sherpa".into()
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
    //! Features: F1 tray menu shape; F11 pause check.
    use super::*;

    #[test]
    fn tray_menu_toggles_show_hide_and_pause() {
        let shown = menu_items(true, true);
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
                    } if id == "pause"
                )
            }),
            "pause checked"
        );
        assert!(
            !shown
                .iter()
                .any(|i| matches!(i, TrayItem::Check { id, .. } if id == "mute")),
            "mute must not appear (SHE-18)"
        );

        let hidden = menu_items(false, false);
        assert!(
            hidden
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "show")),
            "hidden portrait → Show action"
        );
        assert!(
            hidden
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "quit")),
            "quit present"
        );
        assert!(
            shown
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "comment")),
            "Ask Sherpa present"
        );
        assert!(
            shown
                .iter()
                .any(|i| matches!(i, TrayItem::Action { id, .. } if id == "settings")),
            "Settings present"
        );
    }

    #[test]
    fn tray_icon_byte_length_matches_rgba() {
        let icon = icon();
        let _ = TraySpec::new(TRAY_ID, "Sherpa", icon);
    }
}
