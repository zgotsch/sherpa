//! Background coach loop: allowlist gate → capture → Decisions → optional commentary / highlight.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::AppHandle;

use crate::capture::{
    self, CaptureBackend, CaptureError, PlatformCaptureBackend, is_allowed,
};
use crate::openai::{OpenAiClient, SpeakDecision, decide_and_maybe_comment};
use crate::overlay::AttentionOverlay;
use crate::secrets;
use crate::ui::{PrivacyStatus, State};

/// Shared mute/pause flags toggled by the UI, read by the coach thread.
#[derive(Default)]
pub struct ControlFlags {
    pub muted: AtomicBool,
    pub paused: AtomicBool,
}

impl ControlFlags {
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

const POLL_EVERY: Duration = Duration::from_secs(2);
const DECIDE_EVERY: Duration = Duration::from_secs(45);
const PERMISSION_BACKOFF: Duration = Duration::from_secs(90);
const TRANSIENT_ERROR_BACKOFF: Duration = Duration::from_secs(60);

pub fn spawn(
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    attention: AttentionOverlay,
) {
    std::thread::Builder::new()
        .name("sherpa-coach".into())
        .spawn(move || run_loop(handle, flags, attention))
        .ok();
}

fn run_loop(
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    attention: AttentionOverlay,
) {
    // Eligible immediately on first allowlisted focus.
    let mut next_decide_at = Instant::now();
    let mut last_status_key = String::new();
    let mut permission_prompted = false;
    let mut permission_notice_sent = false;

    loop {
        std::thread::sleep(POLL_EVERY);

        if flags.muted() {
            attention.clear();
            set_status(&handle, &mut last_status_key, PrivacyStatus::Muted, None);
            continue;
        }
        if flags.paused() {
            attention.clear();
            set_status(&handle, &mut last_status_key, PrivacyStatus::Paused, None);
            continue;
        }

        let backend =
            PlatformCaptureBackend::with_halt_flags(flags.muted(), flags.paused());
        let front = match backend.frontmost_app() {
            Ok(v) => v,
            Err(err) => {
                eprintln!("sherpa: frontmost probe failed: {err}");
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                continue;
            }
        };

        let Some(front) = front else {
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            continue;
        };

        let Some(allowed) = is_allowed(&front.bundle_id) else {
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            continue;
        };

        // Soft-fail Screen Recording before any capture/network work.
        if !capture::screen_recording_granted() {
            if !permission_prompted {
                permission_prompted = true;
                let _ = capture::request_screen_recording();
            }
            if !capture::screen_recording_granted() {
                attention.clear();
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::NeedsPermission,
                    Some(allowed.display_name),
                );
                if !permission_notice_sent {
                    permission_notice_sent = true;
                    handle.update(|s, _| {
                        s.comment = capture::PERMISSION_HINT.into();
                    });
                }
                // Stay off the network; check again after a longer quiet period.
                next_decide_at = Instant::now() + PERMISSION_BACKOFF;
                continue;
            }
            permission_notice_sent = false;
        } else if permission_notice_sent {
            permission_notice_sent = false;
        }

        set_status(
            &handle,
            &mut last_status_key,
            PrivacyStatus::Watching,
            Some(allowed.display_name),
        );

        if Instant::now() < next_decide_at {
            continue;
        }

        let Some(api_key) = secrets::resolve_api_key() else {
            // Stay watching; UI already shows missing-key hint.
            continue;
        };

        set_status(
            &handle,
            &mut last_status_key,
            PrivacyStatus::Sending,
            Some(allowed.display_name),
        );

        let frame = match backend.capture_allowlisted_frontmost() {
            Ok(frame) => frame,
            Err(CaptureError::NotAllowlisted) | Err(CaptureError::Halted) => {
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                continue;
            }
            Err(CaptureError::PermissionDenied) => {
                attention.clear();
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::NeedsPermission,
                    Some(allowed.display_name),
                );
                if !permission_notice_sent {
                    permission_notice_sent = true;
                    handle.update(|s, _| {
                        s.comment = capture::PERMISSION_HINT.into();
                    });
                }
                next_decide_at = Instant::now() + PERMISSION_BACKOFF;
                continue;
            }
            Err(err) => {
                eprintln!("sherpa: capture failed: {err}");
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::Watching,
                    Some(allowed.display_name),
                );
                next_decide_at = Instant::now() + TRANSIENT_ERROR_BACKOFF;
                continue;
            }
        };

        let Some(frame) = frame else {
            set_status(
                &handle,
                &mut last_status_key,
                PrivacyStatus::Watching,
                Some(allowed.display_name),
            );
            continue;
        };

        next_decide_at = Instant::now() + DECIDE_EVERY;
        let client = OpenAiClient::new(api_key);
        let data_url = frame.data_url();
        match decide_and_maybe_comment(
            &client,
            &data_url,
            frame.app.display_name,
            frame.window_title.as_deref(),
        ) {
            Ok((decision, reply)) => {
                if let Some(reply) = reply.as_ref()
                    && let (Some(region), Some(bounds)) =
                        (reply.attention, frame.window_bounds)
                {
                    attention.highlight(region.on_window(bounds));
                }

                match decision {
                    SpeakDecision::Speak { situation, .. } => {
                        let label = frame.app.display_name.to_string();
                        let text = reply
                            .map(|r| r.comment)
                            .filter(|c| !c.is_empty())
                            .unwrap_or_else(|| "(no comment text)".into());
                        handle.update(move |s, _| {
                            s.privacy = PrivacyStatus::Watching;
                            s.last_frontmost = Some(label);
                            s.comment = text;
                            let _ = situation;
                        });
                        last_status_key.clear();
                    }
                    SpeakDecision::Skip { reason, highlight } => {
                        eprintln!("sherpa: skip ({reason}, highlight={highlight})");
                        set_status(
                            &handle,
                            &mut last_status_key,
                            PrivacyStatus::Watching,
                            Some(allowed.display_name),
                        );
                    }
                }
            }
            Err(err) => {
                eprintln!("sherpa: openai failed: {err}");
                let msg = format!("OpenAI error (will retry): {err}");
                handle.update(move |s, _| {
                    s.privacy = PrivacyStatus::Watching;
                    s.comment = msg;
                });
                last_status_key.clear();
                next_decide_at = Instant::now() + TRANSIENT_ERROR_BACKOFF;
            }
        }
    }
}

fn set_status(
    handle: &AppHandle<State>,
    last_key: &mut String,
    privacy: PrivacyStatus,
    app: Option<&str>,
) {
    let key = format!("{privacy:?}:{}", app.unwrap_or(""));
    if key == *last_key {
        return;
    }
    *last_key = key;
    let app_owned = app.map(str::to_string);
    handle.update(move |s, _| {
        if s.muted {
            s.privacy = PrivacyStatus::Muted;
            s.last_frontmost = None;
            return;
        }
        if s.paused {
            s.privacy = PrivacyStatus::Paused;
            s.last_frontmost = None;
            return;
        }
        s.privacy = privacy;
        if let Some(name) = app_owned {
            s.last_frontmost = Some(name);
        } else if !matches!(privacy, PrivacyStatus::NeedsPermission) {
            s.last_frontmost = None;
        }
    });
}
