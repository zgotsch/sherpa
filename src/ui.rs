//! Portrait companion UI stubs: mute / pause / always-on-top + placeholder commentary.

#![allow(dead_code)] // Watching/Sending status values land with the capture loop

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{Color, Cx, El, WindowHandle, col, el, row, text};

use crate::capture::{self, AllowedApp};

pub const PORTRAIT_SIZE: (f32, f32) = (300.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (260.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (360.0, 900.0);

pub const PLACEHOLDER_COMMENT: &str =
    "You're in the auth middleware — tokens get validated before the handler. \
     When you're ready, I'll notice the next meaningful focus change.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyStatus {
    Idle,
    Watching,
    Sending,
    Muted,
    Paused,
}

impl PrivacyStatus {
    fn label(self, app: Option<&str>) -> String {
        match self {
            Self::Idle => "Idle".into(),
            Self::Watching => match app {
                Some(name) => format!("Watching {name}"),
                None => "Watching".into(),
            },
            Self::Sending => "Sending".into(),
            Self::Muted => "Muted".into(),
            Self::Paused => "Paused".into(),
        }
    }

    fn color(self, t: &tok::Theme) -> Color {
        match self {
            Self::Idle => t.text_secondary,
            Self::Watching => tok::accent(2, true),
            Self::Sending => tok::accent(0, true),
            Self::Muted | Self::Paused => t.text_secondary,
        }
    }
}

pub struct State {
    pub muted: bool,
    pub paused: bool,
    pub always_on_top: bool,
    pub privacy: PrivacyStatus,
    pub comment: String,
    pub api_key_present: bool,
    pub last_frontmost: Option<String>,
    pub window: Arc<Mutex<Option<WindowHandle>>>,
}

fn toggle_chip(label: &str, on: bool, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(true);
    let fill = if on {
        tok::accent(0, true).alpha(0.22)
    } else {
        t.control_off.alpha(0.55)
    };
    let stroke = if on {
        tok::accent(0, true)
    } else {
        t.card_border
    };
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, stroke)
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn status_pill(s: &State) -> El {
    let t = tok::theme(true);
    let label = s.privacy.label(s.last_frontmost.as_deref());
    el()
        .px(10.0)
        .py(6.0)
        .radius(999.0)
        .fill(s.privacy.color(&t).alpha(0.16))
        .child(text(label).font(type_::LABEL).color(s.privacy.color(&t)))
}

fn recompute_privacy(s: &mut State) {
    s.privacy = if s.muted {
        PrivacyStatus::Muted
    } else if s.paused {
        PrivacyStatus::Paused
    } else {
        PrivacyStatus::Idle
    };
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let allowlist = capture::default_allowlist()
        .iter()
        .map(|a: &AllowedApp| a.display_name)
        .collect::<Vec<_>>()
        .join(" · ");

    let key_hint = if s.api_key_present {
        "API key: found (env/Keychain stub)"
    } else {
        "API key: missing — set OPENAI_API_KEY"
    };

    col()
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(14.0)
        .fill(t.bg)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Sherpa").font(type_::TITLE).color(t.text))
                .child(
                    text("Pair coach · allowlisted editors only")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(status_pill(s))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(toggle_chip("Mute", s.muted, |s| {
                    s.muted = !s.muted;
                    recompute_privacy(s);
                }))
                .child(toggle_chip("Pause", s.paused, |s| {
                    s.paused = !s.paused;
                    recompute_privacy(s);
                }))
                .child(toggle_chip("On top", s.always_on_top, |s| {
                    s.always_on_top = !s.always_on_top;
                    if let Ok(guard) = s.window.lock()
                        && let Some(handle) = guard.as_ref()
                    {
                        handle.set_always_on_top(s.always_on_top);
                    }
                })),
        )
        .child(
            el()
                .w_full()
                .grow(1.0)
                .padding(14.0)
                .radius(12.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    col()
                        .w_full()
                        .gap(10.0)
                        .child(
                            text("Lead")
                                .font(type_::LABEL)
                                .color(tok::accent(2, true)),
                        )
                        .child(text(s.comment.as_str()).font(type_::BODY).color(t.text)),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(text(key_hint).font(type_::LABEL).color(t.text_secondary))
                .child(
                    text(format!("Allowlist: {allowlist}"))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                )
                .child(
                    text("Capture + Decisions API: stubs (no frames leave yet)")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
}
