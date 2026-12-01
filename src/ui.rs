//! Portrait companion UI: mute / pause / always-on-top + live commentary + API key.
//!
//! Features: F1 (launch), F2 (status), F4 (API key panel), F10/F11 (mute/pause).
//! SHE-15: all multi-line copy uses `w_full().wrap()` so it stays inside the
//! portrait width (Lead card, API key help, footer meta lines).

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{
    Color, Cx, El, TextEdit, WindowHandle, col, el, row, text, text_input,
};

use crate::capture;
use crate::coach::ControlFlags;
use crate::secrets::{self, ApiKeySource};
use crate::tray::StatusTray;

pub const PORTRAIT_SIZE: (f32, f32) = (300.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (260.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (360.0, 900.0);

pub const PLACEHOLDER_COMMENT: &str =
    "Idle until an allowlisted editor is frontmost. I'll stay quiet in flow \
     and only speak when Decisions says it's worth it.";

/// Body / meta copy constrained to the portrait column width.
fn wrapped(content: impl Into<String>, font: rune::TextStyle, color: Color) -> El {
    text(content)
        .font(font)
        .color(color)
        .w_full()
        .wrap()
}

fn meta_line(content: impl Into<String>, color: Color) -> El {
    wrapped(content, type_::LABEL, color)
}

fn body_copy(content: impl Into<String>, color: Color) -> El {
    wrapped(content, type_::BODY, color)
}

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
    pub tray: Arc<StatusTray>,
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
        .w_full()
        .px(10.0)
        .py(6.0)
        .radius(999.0)
        .fill(s.privacy.color(&t).alpha(0.16))
        .child(
            text(label)
                .font(type_::LABEL)
                .color(s.privacy.color(&t))
                .w_full()
                .wrap()
                .max_lines(2),
        )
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
    s.tray.refresh_menu(s.muted, s.paused);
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
                .child(meta_line(
                    "Pair coach · allowlisted editors only",
                    t.text_secondary,
                )),
        )
        .child(status_pill(s))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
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
                .clip_rounded(12.0)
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
                        .child(
                            body_copy(s.comment.as_str(), t.text).max_lines(18),
                        ),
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
                .clip_rounded(10.0)
                .fill(t.card)
                .border(1.0, t.card_border)
                .child(
                    text("OpenAI API key")
                        .font(type_::LABEL)
                        .color(tok::accent(2, true)),
                )
                .child(meta_line(
                    "Paste once · saved to Keychain for Sherpa.app relaunches. Never logged.",
                    faint,
                ))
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
                        .flex_wrap()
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
                .child(meta_line(s.api_key_status.as_str(), t.text_secondary)),
        );
    }

    root.child(
        col()
            .w_full()
            .gap(4.0)
            .child(meta_line(key_hint(s), t.text_secondary))
            .child(meta_line(
                format!("Allowlist: {allowlist}"),
                t.text_secondary,
            ))
            .child(meta_line(loop_hint, t.text_secondary)),
    )
}

#[cfg(test)]
mod tests {
    //! Features: F1/F4 portrait chrome; SHE-15 overflow copy stays wrappable.
    use super::*;

    #[test]
    fn she15_portrait_copy_is_long_enough_to_need_wrap() {
        // Regression guard: if these shrink to short labels, the overflow bug
        // can return unnoticed. Layout uses wrap(); these strings must stay wide.
        assert!(PLACEHOLDER_COMMENT.len() > 80);
        let allowlist = capture::allowlist_labels().join(" · ");
        assert!(
            format!("Allowlist: {allowlist}").len() > 60,
            "allowlist footer should exceed a single narrow line"
        );
        let missing = key_hint(&State {
            muted: false,
            paused: false,
            always_on_top: false,
            privacy: PrivacyStatus::Idle,
            comment: PLACEHOLDER_COMMENT.into(),
            api_key_present: false,
            api_key_source: None,
            api_key_draft: blank_secure_draft(),
            api_key_panel_open: true,
            api_key_status: String::new(),
            last_frontmost: None,
            window: Arc::new(Mutex::new(None)),
            flags: Arc::new(ControlFlags::default()),
            tray: StatusTray::new(),
        });
        assert!(missing.len() > 40);
    }
}
