//! Portrait companion UI: pause / always-on-top + live commentary.
//!
//! Features: F1 (launch), F2 (status), F11 (pause).
//! SHE-15: all multi-line copy uses `w_full().wrap()` so it stays inside the
//! portrait width (Lead card, footer meta lines).
//! SHE-18: single Pause control (no separate Mute).
//! SHE-20/21: Settings lives in its own window; Comment now force-speaks.

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{Color, Cx, El, WindowHandle, col, el, row, text};

use crate::capture;
use crate::coach::ControlFlags;
use crate::secrets::{self, ApiKeySource};
use crate::settings::SettingsBridge;
use crate::tray::StatusTray;

pub const PORTRAIT_SIZE: (f32, f32) = (300.0, 640.0);
pub const PORTRAIT_MIN: (f32, f32) = (260.0, 480.0);
pub const PORTRAIT_MAX: (f32, f32) = (360.0, 900.0);

/// Height of the Rune custom titlebar band (traffic lights + drag).
/// Matches a normal macOS caption strip; Rune centers the lights in this band.
pub const TITLEBAR_H: f32 = 38.0;

pub const PLACEHOLDER_COMMENT: &str =
    "Idle until an allowlisted editor is frontmost. I'll stay quiet in flow \
     and only speak when Decisions says it's worth it — or tap Comment now.";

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
    /// Settings shows Sherpa on, but `CGPreflightScreenCaptureAccess` is false.
    PermissionMismatch,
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
            Self::PermissionMismatch => "Fix Screen Recording".into(),
            Self::Paused => "Paused".into(),
        }
    }

    fn color(self, t: &tok::Theme) -> Color {
        match self {
            Self::Idle => t.text_secondary,
            Self::Watching => tok::accent(2, true),
            Self::Sending => tok::accent(0, true),
            Self::NeedsPermission | Self::PermissionMismatch => tok::accent(1, true),
            Self::Paused => t.text_secondary,
        }
    }

    fn permission_blocked(self) -> bool {
        matches!(self, Self::NeedsPermission | Self::PermissionMismatch)
    }
}

pub struct State {
    pub paused: bool,
    pub always_on_top: bool,
    pub privacy: PrivacyStatus,
    pub comment: String,
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    pub last_frontmost: Option<String>,
    pub window: Arc<Mutex<Option<WindowHandle>>>,
    pub flags: Arc<ControlFlags>,
    pub tray: Arc<StatusTray>,
    pub settings: SettingsBridge,
}

pub(crate) fn refresh_api_key_presence(s: &mut State) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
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
        .paused
        .store(s.paused, std::sync::atomic::Ordering::Relaxed);
    s.privacy = if s.paused {
        PrivacyStatus::Paused
    } else if s.privacy.permission_blocked() {
        s.privacy
    } else if s.last_frontmost.is_some() {
        PrivacyStatus::Watching
    } else {
        PrivacyStatus::Idle
    };
    s.tray.refresh_menu(s.paused);
}

fn key_hint(s: &State) -> String {
    match s.api_key_source {
        Some(ApiKeySource::Keychain) => "API key: Keychain".into(),
        Some(ApiKeySource::Env) => "API key: env / .env".into(),
        None => "API key: missing — open Settings".into(),
    }
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let insets = cx.chrome_insets();
    let allowlist = capture::allowlist_labels().join(" · ");

    let loop_hint = match s.privacy {
        PrivacyStatus::Sending => "Image leaving machine → Decisions / commentary",
        PrivacyStatus::Watching => "Allowlisted editor focused · capture armed",
        PrivacyStatus::NeedsPermission => {
            "Capture blocked by TCC · no images leave until Screen Recording is on"
        }
        PrivacyStatus::PermissionMismatch => {
            "Settings on, preflight off · toggle Sherpa off/on, relaunch, then Recheck"
        }
        PrivacyStatus::Paused => "Paused · no capture, network, speech, or comments",
        PrivacyStatus::Idle => "Outside allowlist · no capture, no network",
    };

    let mut body = col()
        .w_full()
        .grow(1.0)
        .padding(16.0)
        .gap(14.0)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(text("Pair coach").font(type_::TITLE).color(t.text))
                .child(meta_line("Allowlisted editors only", t.text_secondary)),
        )
        .child(status_pill(s))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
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
                }))
                .child(action_chip("Comment now", |s| {
                    refresh_api_key_presence(s);
                    match crate::coach::comment_now_ui_decision(s.paused, s.api_key_present) {
                        crate::coach::CommentNowUiDecision::RefusePaused => {
                            s.comment =
                                "Unpause first — Comment now needs capture + network.".into();
                        }
                        crate::coach::CommentNowUiDecision::OpenSettingsMissingKey => {
                            s.comment =
                                "Need an API key before I can comment — open Settings.".into();
                            s.settings.open();
                        }
                        crate::coach::CommentNowUiDecision::QueueForceSpeak => {
                            s.flags.request_force_speak();
                            s.comment =
                                "Comment now queued — focus an allowlisted editor if needed…"
                                    .into();
                        }
                    }
                }))
                .child(action_chip("Settings", |s| {
                    refresh_api_key_presence(s);
                    s.settings.open();
                })),
        );

    if s.privacy.permission_blocked() {
        let mismatch = s.privacy == PrivacyStatus::PermissionMismatch;
        body = body.child(
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(action_chip("Screen Recording…", |_| {
                    capture::open_screen_recording_settings();
                }))
                .child(action_chip(
                    if mismatch {
                        "Recheck"
                    } else {
                        "Retry permission"
                    },
                    move |s| {
                        // Mismatch path: never re-prompt — only re-read preflight
                        // after the user toggles Settings and relaunches.
                        let granted = if mismatch {
                            capture::screen_recording_granted()
                        } else {
                            capture::request_screen_recording()
                        };
                        if granted {
                            s.privacy = if s.last_frontmost.is_some() {
                                PrivacyStatus::Watching
                            } else {
                                PrivacyStatus::Idle
                            };
                            s.comment = PLACEHOLDER_COMMENT.into();
                            return;
                        }
                        let settings_on = capture::running_as_packaged_sherpa()
                            && capture::settings_appears_granted_for_sherpa() == Some(true);
                        if mismatch || settings_on {
                            s.privacy = PrivacyStatus::PermissionMismatch;
                            s.comment = capture::PERMISSION_HINT_MISMATCH.into();
                        } else {
                            s.privacy = PrivacyStatus::NeedsPermission;
                            s.comment = capture::PERMISSION_HINT_MISSING.into();
                        }
                        capture::open_screen_recording_settings();
                    },
                )),
        );
    }

    body = body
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
                        .child(body_copy(s.comment.as_str(), t.text).max_lines(18)),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(meta_line(key_hint(s), t.text_secondary))
                .child(meta_line(
                    format!("Allowlist: {allowlist}"),
                    t.text_secondary,
                ))
                .child(meta_line(loop_hint, t.text_secondary)),
        );

    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(
            // Drag band under AppKit traffic lights. Title is centered on the
            // full window width (macOS caption style); lights overlay the leading edge.
            el()
                .w_full()
                .h(insets.height.max(TITLEBAR_H))
                .border_sides([0.0, 0.0, 0.5, 0.0], t.card_border.alpha(0.7))
                .window_drag()
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .center()
                        .window_drag()
                        .child(
                            text("Sherpa")
                                .font(type_::LABEL)
                                .color(t.text_secondary),
                        ),
                ),
        )
        .child(body)
}

#[cfg(test)]
mod tests {
    //! Features: F1 portrait chrome; SHE-15 overflow copy stays wrappable.
    use super::*;

    #[test]
    fn she15_portrait_copy_is_long_enough_to_need_wrap() {
        assert!(PLACEHOLDER_COMMENT.len() > 80);
        let allowlist = capture::allowlist_labels().join(" · ");
        assert!(
            format!("Allowlist: {allowlist}").len() > 60,
            "allowlist footer should exceed a single narrow line"
        );
        let missing = key_hint(&State {
            paused: false,
            always_on_top: false,
            privacy: PrivacyStatus::Idle,
            comment: PLACEHOLDER_COMMENT.into(),
            api_key_present: false,
            api_key_source: None,
            last_frontmost: None,
            window: Arc::new(Mutex::new(None)),
            flags: Arc::new(ControlFlags::default()),
            tray: StatusTray::new(),
            settings: SettingsBridge::new(),
        });
        assert!(missing.len() > 20);
        assert!(missing.contains("Settings"));
    }
}
