//! Portrait companion UI: mute / pause / always-on-top + live commentary.

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{Color, Cx, El, WindowHandle, col, el, row, text};

use crate::capture;
use crate::coach::ControlFlags;

pub const PORTRAIT_SIZE: (f32, f32) = (300.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (260.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (360.0, 900.0);

pub const PLACEHOLDER_COMMENT: &str =
    "Idle until an allowlisted editor is frontmost. I'll stay quiet in flow \
     and only speak when Decisions says it's worth it.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyStatus {
    Idle,
    Watching,
    Sending,
    NeedsPermission,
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
            Self::Sending => match app {
                Some(name) => format!("Sending · {name}"),
                None => "Sending".into(),
            },
            Self::NeedsPermission => "Needs Screen Recording".into(),
            Self::Muted => "Muted".into(),
            Self::Paused => "Paused".into(),
        }
    }

    fn color(self, t: &tok::Theme) -> Color {
        match self {
            Self::Idle => t.text_secondary,
            Self::Watching => tok::accent(2, true),
            Self::Sending => tok::accent(0, true),
            Self::NeedsPermission => tok::accent(1, true),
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
    pub flags: Arc<ControlFlags>,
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

fn action_chip(label: &str, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = tok::theme(true);
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(tok::accent(1, true).alpha(0.18))
        .border(1.0, tok::accent(1, true))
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

fn sync_privacy_from_toggles(s: &mut State) {
    s.flags
        .muted
        .store(s.muted, std::sync::atomic::Ordering::Relaxed);
    s.flags
        .paused
        .store(s.paused, std::sync::atomic::Ordering::Relaxed);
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

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let allowlist = capture::allowlist_labels().join(" · ");

    let key_hint = if s.api_key_present {
        "API key: found (OPENAI_API_KEY)"
    } else {
        "API key: missing — export OPENAI_API_KEY"
    };

    let loop_hint = match s.privacy {
        PrivacyStatus::Sending => "Image leaving machine → Decisions / commentary",
        PrivacyStatus::Watching => "Allowlisted editor focused · capture armed",
        PrivacyStatus::NeedsPermission => {
            "Capture blocked by TCC · no images leave until Screen Recording is on"
        }
        PrivacyStatus::Muted | PrivacyStatus::Paused => "Capture + network hard-stopped",
        PrivacyStatus::Idle => "Outside allowlist · no capture, no network",
    };

    let mut root = col()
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
                    sync_privacy_from_toggles(s);
                }))
                .child(toggle_chip("Pause", s.paused, |s| {
                    s.paused = !s.paused;
                    sync_privacy_from_toggles(s);
                }))
                .child(toggle_chip("On top", s.always_on_top, |s| {
                    s.always_on_top = !s.always_on_top;
                    if let Ok(guard) = s.window.lock()
                        && let Some(handle) = guard.as_ref()
                    {
                        handle.set_always_on_top(s.always_on_top);
                    }
                })),
        );

    if s.privacy == PrivacyStatus::NeedsPermission {
        root = root.child(
            row()
                .w_full()
                .gap(8.0)
                .child(action_chip("Open Settings", |_| {
                    capture::open_screen_recording_settings();
                }))
                .child(action_chip("Retry permission", |s| {
                    let granted = capture::request_screen_recording();
                    if granted {
                        s.privacy = if s.last_frontmost.is_some() {
                            PrivacyStatus::Watching
                        } else {
                            PrivacyStatus::Idle
                        };
                        s.comment = PLACEHOLDER_COMMENT.into();
                    } else {
                        s.privacy = PrivacyStatus::NeedsPermission;
                        s.comment = capture::PERMISSION_HINT.into();
                        capture::open_screen_recording_settings();
                    }
                })),
        );
    }

    root.child(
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
            .child(text(loop_hint).font(type_::LABEL).color(t.text_secondary)),
    )
}
