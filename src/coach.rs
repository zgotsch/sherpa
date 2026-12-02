//! Background coach loop: allowlist gate → event cadence → capture → Decisions.
//!
//! Features: F5 (allowlist), F6 (cadence), F7 (comment), F8 (speech), F11 (pause).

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
use crate::settings::SettingsBridge;
use crate::speech;
use crate::ui::{PrivacyStatus, State};

/// Shared pause / dogfood force-speak flags toggled by the UI / tray.
///
/// While paused: no capture, no network, stop speech, no new comments (SHE-18).
/// `force_speak` (SHE-20): next allowlisted turn Speaks even if Decisions Skip.
#[derive(Default)]
pub struct ControlFlags {
    pub paused: AtomicBool,
    pub force_speak: AtomicBool,
}

impl ControlFlags {
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Outbound capture/network must not run while paused.
    pub fn blocks_outbound(&self) -> bool {
        self.paused()
    }

    pub fn request_force_speak(&self) {
        self.force_speak.store(true, Ordering::Relaxed);
    }

    pub fn take_force_speak(&self) -> bool {
        self.force_speak.swap(false, Ordering::Relaxed)
    }
}

/// Portrait / tray Comment now chip gate (SHE-20) — pure over UI state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentNowUiDecision {
    /// Pause is on — refuse and show Unpause copy.
    RefusePaused,
    /// No API key — open Settings, do not queue force-speak.
    OpenSettingsMissingKey,
    /// Queue `force_speak` for the next allowlisted coach turn.
    QueueForceSpeak,
}

/// Decide what the Comment now control should do before touching the coach loop.
pub fn comment_now_ui_decision(paused: bool, api_key_present: bool) -> CommentNowUiDecision {
    if paused {
        CommentNowUiDecision::RefusePaused
    } else if !api_key_present {
        CommentNowUiDecision::OpenSettingsMissingKey
    } else {
        CommentNowUiDecision::QueueForceSpeak
    }
}

/// After a force-speak turn fails to capture / leave the allowlist, requeue.
pub fn requeue_force_speak_after_capture_failure(
    flags: &ControlFlags,
    force_speak_was_active: bool,
) {
    if force_speak_was_active {
        flags.request_force_speak();
    }
}

/// Whether the coach loop may start an outbound capture+network turn.
///
/// Ground rule: off-allowlist or paused ⇒ no capture and no network.
pub fn may_run_outbound_turn(paused: bool, allowlisted: bool) -> bool {
    !paused && allowlisted
}

const POLL_EVERY: Duration = Duration::from_secs(2);
const PERMISSION_BACKOFF: Duration = Duration::from_secs(90);
const TRANSIENT_ERROR_BACKOFF: Duration = Duration::from_secs(60);

pub fn spawn(
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    attention: AttentionOverlay,
    settings: SettingsBridge,
) {
    std::thread::Builder::new()
        .name("sherpa-coach".into())
        .spawn(move || run_loop(handle, flags, attention, settings))
        .ok();
}

fn run_loop(
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    attention: AttentionOverlay,
    settings: SettingsBridge,
) {
    let mut cadence = Cadence::default();
    let mut cooldown_until: Option<Instant> = None;
    let mut last_status_key = String::new();
    let mut permission_gate = capture::PermissionPromptGate::default();
    let mut permission_notice_key = String::new();
    // Bundle id we last raised the portrait for (allowlisted frontmost transition).
    let mut last_raised_bundle: Option<String> = None;

    // Always Pi Durable — warm the sidecar while the user focuses an editor.
    harness::warm_sidecar(secrets::resolve_api_key().as_deref());

    loop {
        std::thread::sleep(POLL_EVERY);
        let now = Instant::now();

        if flags.paused() {
            attention.clear();
            speech::speaker().stop();
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Paused, None);
            continue;
        }

        let backend = PlatformCaptureBackend::with_halt_flags(flags.paused());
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
        // Prompt at most once; Settings-on/preflight-off gets guided toggle UX.
        let perm = capture::ensure_screen_permission(&mut permission_gate);
        if perm.privacy_blocked() {
            attention.clear();
            cadence.reset_focus();
            let privacy = match perm {
                capture::ScreenPermissionState::SettingsOnPreflightOff => {
                    PrivacyStatus::PermissionMismatch
                }
                _ => PrivacyStatus::NeedsPermission,
            };
            set_status(
                &handle,
                &mut last_status_key,
                privacy,
                Some(allowed.display_name),
            );
            let notice_key = format!("{privacy:?}:{}", perm.hint());
            if permission_notice_key != notice_key {
                permission_notice_key = notice_key;
                let hint = perm.hint().to_string();
                handle.update(|s, _| {
                    s.comment = hint;
                });
                // Open Settings once when we enter the mismatch repair path.
                if matches!(privacy, PrivacyStatus::PermissionMismatch) {
                    capture::open_screen_recording_settings();
                }
            }
            cooldown_until = Some(now + PERMISSION_BACKOFF);
            continue;
        }
        permission_notice_key.clear();

        set_status(
            &handle,
            &mut last_status_key,
            PrivacyStatus::Watching,
            Some(allowed.display_name),
        );

        // Comment now bypasses the rate-limit wait (still needs allowlisted focus).
        let force_speak = flags.take_force_speak();
        if !force_speak && cooldown_until.is_some_and(|t| now < t) {
            continue;
        }

        let trigger = if force_speak {
            eprintln!("sherpa: Comment now / force-speak requested");
            Some(crate::cadence::Trigger::FocusEnteredAllowlist)
        } else {
            let snap = FocusSnapshot {
                bundle_id: front.bundle_id.clone(),
                window_title: front.window_title.clone(),
            };
            cadence.observe(now, snap)
        };
        let Some(trigger) = trigger else {
            continue;
        };
        eprintln!("sherpa: cadence trigger={trigger:?} force_speak={force_speak}");

        let Some(api_key) = secrets::resolve_api_key() else {
            // Visible failure: Watching + idle Lead looked "broken" when the key was
            // missing (stale .app / .env not loaded). Surface it in Lead + open Settings.
            eprintln!("sherpa: cadence fired but no API key (Keychain or .env)");
            settings.open();
            handle.update(|s, _| {
                s.api_key_source = secrets::api_key_source();
                s.api_key_present = s.api_key_source.is_some();
                s.comment =
                    "I can see the editor, but I need an OpenAI API key before I can coach. \
                     Open Settings → Save to Keychain (or keep a gitignored .env)."
                        .into();
            });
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
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                cadence.reset_focus();
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                continue;
            }
            Err(CaptureError::PermissionDenied) => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                attention.clear();
                cadence.reset_focus();
                let perm = capture::screen_permission_state(&permission_gate);
                let privacy = match perm {
                    capture::ScreenPermissionState::SettingsOnPreflightOff => {
                        PrivacyStatus::PermissionMismatch
                    }
                    _ => PrivacyStatus::NeedsPermission,
                };
                set_status(
                    &handle,
                    &mut last_status_key,
                    privacy,
                    Some(allowed.display_name),
                );
                let hint = perm.hint().to_string();
                handle.update(move |s, _| {
                    s.comment = hint;
                });
                cooldown_until = Some(now + PERMISSION_BACKOFF);
                continue;
            }
            Err(err) => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                eprintln!("sherpa: capture failed: {err}");
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::Watching,
                    Some(allowed.display_name),
                );
                continue;
            }
        };

        let Some(frame) = frame else {
            requeue_force_speak_after_capture_failure(&flags, force_speak);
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
            force_speak,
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
                        // Speak only when not paused and we have real commentary.
                        if !flags.paused() {
                            speech::speaker().speak(&text);
                        } else {
                            speech::speaker().stop();
                        }
                        let spoken = text.clone();
                        handle.update(move |s, _| {
                            s.privacy = PrivacyStatus::Watching;
                            s.last_frontmost = Some(label);
                            s.comment = spoken;
                            s.api_key_source = secrets::api_key_source();
                            s.api_key_present = s.api_key_source.is_some();
                        });
                        eprintln!("sherpa: spoke ({situation:?}): {text}");
                    }
                    SpeakDecision::Skip { reason, .. } => {
                        let reason = reason.clone();
                        eprintln!("sherpa: decisions skip ({reason})");
                        // Always refresh Lead so Skip isn't mistaken for a dead loop.
                        handle.update(move |s, _| {
                            s.comment = format!(
                                "Watching — staying quiet ({reason}). \
                                 Tap Comment now to force a Speak, or wait for a stuck/explore moment."
                            );
                            s.api_key_source = secrets::api_key_source();
                            s.api_key_present = s.api_key_source.is_some();
                        });
                        set_status(
                            &handle,
                            &mut last_status_key,
                            PrivacyStatus::Watching,
                            Some(allowed.display_name),
                        );
                    }
                }
                cadence.note_decide_attempted(now);
            }
            Err(err) => {
                eprintln!("sherpa: coach turn failed: {err}");
                let msg = format!("Coach error: {err}");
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
        if s.paused {
            s.privacy = PrivacyStatus::Paused;
            s.last_frontmost = None;
            return;
        }
        s.privacy = privacy;
        if let Some(name) = app_owned {
            s.last_frontmost = Some(name);
        } else if !matches!(
            privacy,
            PrivacyStatus::NeedsPermission | PrivacyStatus::PermissionMismatch
        ) {
            s.last_frontmost = None;
        }
    });
}

#[cfg(test)]
mod tests {
    //! Features: F5, F11, SHE-20 (Comment now).
    use super::*;

    #[test]
    fn f11_pause_blocks_outbound() {
        let flags = ControlFlags::default();
        assert!(!flags.blocks_outbound());

        flags.paused.store(true, Ordering::Relaxed);
        assert!(flags.blocks_outbound());
        assert!(flags.paused());

        flags.paused.store(false, Ordering::Relaxed);
        assert!(!flags.blocks_outbound());
    }

    #[test]
    fn f5_f11_may_run_outbound_only_when_live_and_allowlisted() {
        assert!(!may_run_outbound_turn(true, true));
        assert!(!may_run_outbound_turn(false, false));
        assert!(!may_run_outbound_turn(true, false));
        assert!(may_run_outbound_turn(false, true));
    }

    #[test]
    fn she20_comment_now_ui_refuses_when_paused() {
        assert_eq!(
            comment_now_ui_decision(true, true),
            CommentNowUiDecision::RefusePaused
        );
    }

    #[test]
    fn she20_comment_now_ui_opens_settings_without_key() {
        assert_eq!(
            comment_now_ui_decision(false, false),
            CommentNowUiDecision::OpenSettingsMissingKey
        );
    }

    #[test]
    fn she20_comment_now_ui_queues_when_ready() {
        assert_eq!(
            comment_now_ui_decision(false, true),
            CommentNowUiDecision::QueueForceSpeak
        );
    }

    #[test]
    fn she20_force_speak_take_and_requeue() {
        let flags = ControlFlags::default();
        flags.request_force_speak();
        assert!(flags.force_speak.load(Ordering::Relaxed));
        assert!(flags.take_force_speak());
        assert!(!flags.force_speak.load(Ordering::Relaxed));
        requeue_force_speak_after_capture_failure(&flags, true);
        assert!(flags.force_speak.load(Ordering::Relaxed));
        requeue_force_speak_after_capture_failure(&flags, false);
        assert!(flags.take_force_speak());
        assert!(!flags.force_speak.load(Ordering::Relaxed));
    }

    #[test]
    fn she20_force_speak_bypasses_cooldown_gate() {
        // Mirrors the coach loop: force_speak skips the cooldown continue.
        let cooldown_active = true;
        let force_speak = true;
        let blocked = !force_speak && cooldown_active;
        assert!(!blocked);
        let force_speak = false;
        let blocked = !force_speak && cooldown_active;
        assert!(blocked);
    }
}
