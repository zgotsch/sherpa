//! Portrait companion UI: mute / pause / always-on-top + live commentary + API key.

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{
    Color, Cx, El, TextEdit, WindowHandle, col, el, row, text, text_input,
};

use crate::capture;
use crate::coach::ControlFlags;
use crate::secrets::{self, ApiKeySource};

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
    pub api_key_source: Option<ApiKeySource>,
    pub api_key_draft: TextEdit,
    pub api_key_panel_open: bool,
    pub api_key_status: String,
    pub last_frontmost: Option<String>,
    pub window: Arc<Mutex<Option<WindowHandle>>>,
    pub flags: Arc<ControlFlags>,
}

fn refresh_api_key_presence(s: &mut State) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
}

fn blank_secure_draft() -> TextEdit {
    TextEdit::new("").secure()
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

fn key_hint(s: &State) -> String {
    match s.api_key_source {
        Some(ApiKeySource::Keychain) => "API key: Keychain (com.zgotsch.sherpa)".into(),
        Some(ApiKeySource::Env) => "API key: env OPENAI_API_KEY (Keychain preferred)".into(),
        None => "API key: missing — paste below or export OPENAI_API_KEY".into(),
    }
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let allowlist = capture::allowlist_labels().join(" · ");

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
                    if s.muted {
                        crate::speech::speaker().stop();
                    }
                }))
                .child(toggle_chip("Pause", s.paused, |s| {
                    s.paused = !s.paused;
                    sync_privacy_from_toggles(s);
                    if s.paused {
                        crate::speech::speaker().stop();
                    }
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

    root = root
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(toggle_chip("API key", s.api_key_panel_open, |s| {
                    s.api_key_panel_open = !s.api_key_panel_open;
                    if !s.api_key_panel_open {
                        s.api_key_draft = blank_secure_draft();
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
        );

    if s.api_key_panel_open {
        let faint = t.text_secondary;
        root = root.child(
            col()
                .w_full()
                .gap(8.0)
                .padding(12.0)
                .radius(10.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    text("OpenAI API key")
                        .font(type_::LABEL)
                        .color(tok::accent(2, true)),
                )
                .child(
                    text("Paste once · saved to Keychain for Sherpa.app relaunches. Never logged.")
                        .font(type_::LABEL)
                        .color(faint),
                )
                .child(
                    text_input(&s.api_key_draft, type_::BODY)
                        .key("api-key")
                        .single_line()
                        .secure()
                        .w_full()
                        .padding(8.0)
                        .radius(8.0)
                        .fill(t.bg)
                        .border(1.0, t.card_border)
                        .placeholder("sk-…", faint)
                        .label("OpenAI API key")
                        .on_edit(|s: &mut State| &mut s.api_key_draft),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(action_chip("Save to Keychain", |s| {
                            let draft = s.api_key_draft.text.trim().to_string();
                            // Clear the field before any fallible work so a paint never keeps it.
                            s.api_key_draft = blank_secure_draft();
                            match secrets::save_api_key(&draft) {
                                Ok(()) => {
                                    refresh_api_key_presence(s);
                                    s.api_key_status = "Saved to Keychain.".into();
                                    s.api_key_panel_open = false;
                                }
                                Err(err) => {
                                    // err is store-status only; draft already cleared.
                                    s.api_key_status = format!("Save failed: {err}");
                                }
                            }
                        }))
                        .child(action_chip("Clear Keychain", |s| {
                            s.api_key_draft = blank_secure_draft();
                            match secrets::clear_api_key() {
                                Ok(()) => {
                                    refresh_api_key_presence(s);
                                    s.api_key_status = "Keychain item cleared.".into();
                                }
                                Err(err) => {
                                    s.api_key_status = format!("Clear failed: {err}");
                                }
                            }
                        })),
                )
                .child(
                    text(s.api_key_status.as_str())
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    root.child(
        col()
            .w_full()
            .gap(4.0)
            .child(text(key_hint(s)).font(type_::LABEL).color(t.text_secondary))
            .child(
                text(format!("Allowlist: {allowlist}"))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            )
            .child(text(loop_hint).font(type_::LABEL).color(t.text_secondary)),
    )
}
