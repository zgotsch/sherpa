//! Background coach loop: allowlist gate → event cadence → capture → Decisions.
//!
//! Features: F5 (allowlist), F6 (cadence), F7 (comment), F8 (speech), F10/F11 (mute/pause).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::AppHandle;

use crate::cadence::{Cadence, FocusSnapshot};
use crate::capture::{
    self, CaptureBackend, CaptureError, PlatformCaptureBackend, is_allowed,
};
use crate::harness;
use crate::openai::SpeakDecision;
use crate::overlay::AttentionOverlay;
use crate::portrait;
use crate::secrets;
use crate::speech;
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

    /// Outbound capture/network must not run while muted or paused.
    pub fn blocks_outbound(&self) -> bool {
        self.muted() || self.paused()
    }
}

const POLL_EVERY: Duration = Duration::from_secs(2);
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
    let mut cadence = Cadence::default();
    let mut cooldown_until: Option<Instant> = None;
    let mut last_status_key = String::new();
    let mut permission_prompted = false;
    let mut permission_notice_sent = false;
    // Bundle id we last raised the portrait for (allowlisted frontmost transition).
    let mut last_raised_bundle: Option<String> = None;

    // Always Pi Durable — warm the sidecar while the user focuses an editor.
    harness::warm_sidecar(secrets::resolve_api_key().as_deref());

    loop {
        std::thread::sleep(POLL_EVERY);
        let now = Instant::now();

        if flags.muted() {
            attention.clear();
            speech::speaker().stop();
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Muted, None);
            continue;
        }
        if flags.paused() {
            attention.clear();
            speech::speaker().stop();
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Paused, None);
            continue;
        }

        let backend =
            PlatformCaptureBackend::with_halt_flags(flags.muted(), flags.paused());
        let front = match backend.frontmost_app() {
            Ok(v) => v,
            Err(err) => {
                eprintln!("sherpa: frontmost probe failed: {err}");
                cadence.reset_focus();
                last_raised_bundle = None;
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                continue;
            }
        };

        let Some(front) = front else {
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            continue;
        };

        let Some(allowed) = is_allowed(&front.bundle_id) else {
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            continue;
        };

        // Allowlisted editor just became (or switched to) frontmost → raise portrait
        // without stealing key focus from the editor (orderFrontRegardless).
        if last_raised_bundle.as_deref() != Some(allowed.bundle_id) {
            last_raised_bundle = Some(allowed.bundle_id.to_string());
            portrait::raise_without_focus(&handle);
        }

        // Soft-fail Screen Recording before any capture/network work.
        if !capture::screen_recording_granted() {
            if !permission_prompted {
                permission_prompted = true;
                let _ = capture::request_screen_recording();
            }
            if !capture::screen_recording_granted() {
                attention.clear();
                cadence.reset_focus();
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
                cooldown_until = Some(now + PERMISSION_BACKOFF);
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

        if cooldown_until.is_some_and(|t| now < t) {
            continue;
        }

        let snap = FocusSnapshot {
            bundle_id: front.bundle_id.clone(),
            window_title: front.window_title.clone(),
        };
        let Some(trigger) = cadence.observe(now, snap) else {
            continue;
        };
        eprintln!("sherpa: cadence trigger={trigger:?}");

        let Some(api_key) = secrets::resolve_api_key() else {
            // Stay watching; UI already shows missing-key hint. Don't burn the event forever —
            // note the attempt so we wait for the next meaningful change / heartbeat.
            cadence.note_decide_attempted(now);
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
                cadence.reset_focus();
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                continue;
            }
            Err(CaptureError::PermissionDenied) => {
                attention.clear();
                cadence.reset_focus();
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
                cooldown_until = Some(now + PERMISSION_BACKOFF);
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
                cooldown_until = Some(now + TRANSIENT_ERROR_BACKOFF);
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

        let brain = harness::brain(api_key);
        let data_url = frame.data_url();
        match brain.decide_and_maybe_comment(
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
                        // Speak only when unmuted and we have real commentary.
                        if !flags.muted() {
                            speech::speaker().speak(&text);
                        } else {
                            speech::speaker().stop();
                        }
                        let spoken = text.clone();
                        handle.update(move |s, _| {
                            s.privacy = PrivacyStatus::Watching;
                            s.last_frontmost = Some(label);
                            s.comment = spoken;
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
                cooldown_until = Some(Instant::now() + TRANSIENT_ERROR_BACKOFF);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f10_f11_control_flags_block_outbound() {
        let flags = ControlFlags::default();
        assert!(!flags.blocks_outbound());

        flags.muted.store(true, Ordering::Relaxed);
        assert!(flags.blocks_outbound());
        assert!(flags.muted());

        flags.muted.store(false, Ordering::Relaxed);
        flags.paused.store(true, Ordering::Relaxed);
        assert!(flags.blocks_outbound());
        assert!(flags.paused());
    }
}
