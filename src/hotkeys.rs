//! Global Sherpa shortcuts. Modifier chords only — never bare ↵ / esc.
//!
//! Show line: ⌘⌥L
//! Dismiss / Decline: ⌘⌥.
//! Allow: ⌘↵ (already a modifier chord)

use crate::interactions::{OpenCard, ShortcutAction};

pub const SHOW_LINE_KEY: &str = "⌘⌥L";
pub const DISMISS_KEY: &str = "⌘⌥.";
pub const ALLOW_KEY: &str = "⌘↵";

/// Key + modifier snapshot for [`shortcut_action`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ShortcutKeys {
    pub enter: bool,
    pub escape: bool,
    pub period: bool,
    pub letter_l: bool,
    pub cmd: bool,
    pub alt: bool,
    pub shift: bool,
}

/// Route a key event. Bare Enter/Escape never fire Show line or Dismiss.
pub fn shortcut_action(keys: ShortcutKeys, open: Option<&OpenCard>) -> ShortcutAction {
    let _ = (keys.escape, keys.shift);
    if keys.cmd && keys.enter {
        return match open {
            Some(OpenCard::EditRequest { .. }) => ShortcutAction::Allow,
            _ => ShortcutAction::None,
        };
    }
    if keys.cmd && keys.alt && keys.letter_l && crate::interactions::open_has_line(open) {
        return ShortcutAction::ShowLine;
    }
    if keys.cmd && keys.alt && keys.period {
        return match open {
            Some(OpenCard::EditRequest { .. }) | Some(OpenCard::Comment { .. }) => {
                ShortcutAction::DismissOrDecline
            }
            // Applied: Undo stays. Esc / dismiss must not clear it.
            Some(OpenCard::Applied { .. }) | None => ShortcutAction::None,
        };
    }
    ShortcutAction::None
}

/// Listen-only tap so the chords work while an editor is focused.
/// Requires Input Monitoring on modern macOS. Failure is silent; Access documents it.
#[cfg(target_os = "macos")]
pub fn install_global_monitor() {
    macos::install();
}

#[cfg(not(target_os = "macos"))]
pub fn install_global_monitor() {}

/// True when a Sherpa window is the focused app — portrait `on_key` already handles chords.
#[cfg(target_os = "macos")]
fn sherpa_is_focused() -> bool {
    matches!(
        crate::capture::frontmost::frontmost_app(),
        Ok(Some(front)) if front.pid == Some(std::process::id() as i32)
    )
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{ShortcutKeys, sherpa_is_focused, shortcut_action};
    use crate::interactions::ShortcutAction;
    use crate::ui;
    use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
    use core_graphics::event::{
        CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
        EventField,
    };

    pub fn install() {
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::ListenOnly,
            vec![CGEventType::KeyDown],
            |_proxy, _etype, event| {
                let flags = event.get_flags();
                let cmd = flags.contains(core_graphics::event::CGEventFlags::CGEventFlagCommand);
                let alt = flags.contains(core_graphics::event::CGEventFlags::CGEventFlagAlternate);
                let shift = flags.contains(core_graphics::event::CGEventFlags::CGEventFlagShift);
                let keycode =
                    event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
                // ANSI: Return=36, L=37, period=47, Escape=53
                let enter = keycode == 36;
                let letter_l = keycode == 37;
                let period = keycode == 47;
                let escape = keycode == 53;
                if sherpa_is_focused() {
                    return None;
                }
                if let Some(handle) = ui::portrait_app_handle() {
                    handle.update(move |s, _| {
                        if escape && s.ix.listening {
                            ui::cancel_listening_from_key(s);
                            return;
                        }
                        if s.ix.listening {
                            return;
                        }
                        match shortcut_action(
                            ShortcutKeys {
                                enter,
                                escape,
                                period,
                                letter_l,
                                cmd,
                                alt,
                                shift,
                            },
                            s.ix.open.as_ref(),
                        ) {
                            ShortcutAction::ShowLine => ui::action_show_line(s),
                            ShortcutAction::DismissOrDecline => ui::action_dismiss_or_decline(s),
                            ShortcutAction::Allow => ui::action_allow_edit(s),
                            ShortcutAction::None => {}
                        }
                    });
                }
                None
            },
        );
        match tap {
            Ok(tap) => {
                if let Ok(source) = tap.mach_port.create_runloop_source(0) {
                    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
                    tap.enable();
                    std::mem::forget((tap, source));
                }
            }
            Err(_) => {
                eprintln!("sherpa: global shortcuts need Input Monitoring");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interactions::OpenCard;

    fn comment() -> OpenCard {
        OpenCard::Comment {
            body: "x".into(),
            tag: crate::interactions::SpeakTag::Mistake,
            line_ref: Some(("day07.ml".into(), 8)),
            has_attention: true,
        }
    }

    #[test]
    fn bare_enter_and_esc_do_nothing() {
        let open = comment();
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    enter: true,
                    ..Default::default()
                },
                Some(&open)
            ),
            ShortcutAction::None
        );
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    escape: true,
                    ..Default::default()
                },
                Some(&open)
            ),
            ShortcutAction::None
        );
    }

    #[test]
    fn chords_fire_show_line_dismiss_and_allow() {
        let open = comment();
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    letter_l: true,
                    cmd: true,
                    alt: true,
                    ..Default::default()
                },
                Some(&open)
            ),
            ShortcutAction::ShowLine
        );
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    period: true,
                    cmd: true,
                    alt: true,
                    ..Default::default()
                },
                Some(&open)
            ),
            ShortcutAction::DismissOrDecline
        );
        let edit = OpenCard::EditRequest {
            proposal: crate::editor_bridge::EditProposal {
                file: "day07.ml".into(),
                line: 8,
                rationale: "fix".into(),
                scope: "edits line 8 only".into(),
                before: "b1".into(),
                after: "compare".into(),
            },
            allow_note: None,
        };
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    enter: true,
                    cmd: true,
                    ..Default::default()
                },
                Some(&edit)
            ),
            ShortcutAction::Allow
        );
        let applied = OpenCard::Applied {
            line: 8,
            file: "day07.ml".into(),
            note: "Applied to line 8".into(),
            before: "b1".into(),
            after: "compare".into(),
        };
        assert_eq!(
            shortcut_action(
                ShortcutKeys {
                    escape: true,
                    period: true,
                    cmd: true,
                    alt: true,
                    ..Default::default()
                },
                Some(&applied)
            ),
            ShortcutAction::None
        );
    }
}
