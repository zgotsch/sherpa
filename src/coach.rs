//! Background decide loop: allowlist gate → event cadence → capture → Decisions.
//!
//! Features: F5 (allowlist), F6 (cadence), F7 (comment), F8 (speech), F11 (pause).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::AppHandle;

use crate::cadence::{Cadence, FocusSnapshot};
use crate::capture::{
    self, CaptureBackend, CaptureError, CaptureFrame, PlatformCaptureBackend, is_allowed,
};
use crate::harness;
use crate::openai::{SherpaReply, SpeakDecision};
use crate::overlay::AttentionOverlay;
use crate::portrait;
use crate::secrets;
use crate::settings::SettingsBridge;
use crate::speech;
use crate::ui::{PrivacyStatus, State};

type DecideFn<'a> =
    dyn Fn(&CaptureFrame) -> Result<(SpeakDecision, Option<SherpaReply>), String> + 'a;

/// Shared pause / dogfood force-speak flags toggled by the UI / tray.
///
/// While paused: no capture, no network, stop speech, no new comments (SHE-18).
/// `force_speak` (SHE-20): next allowlisted turn Speaks even if Decisions Skip.
pub struct ControlFlags {
    pub paused: AtomicBool,
    pub force_speak: AtomicBool,
    /// Typed Ask Sherpa question waiting for the next force-speak turn.
    pending_ask: Mutex<Option<String>>,
}

impl Default for ControlFlags {
    fn default() -> Self {
        Self {
            paused: AtomicBool::new(false),
            force_speak: AtomicBool::new(false),
            pending_ask: Mutex::new(None),
        }
    }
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
        crate::activity::notify_control();
    }

    pub fn take_force_speak(&self) -> bool {
        self.force_speak.swap(false, Ordering::Relaxed)
    }

    pub fn force_speak_pending(&self) -> bool {
        self.force_speak.load(Ordering::Relaxed)
    }

    pub fn set_pending_ask(&self, question: Option<String>) {
        let mut guard = self.pending_ask.lock().unwrap_or_else(|e| e.into_inner());
        *guard = question.and_then(|q| {
            let t = q.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        });
    }

    pub fn take_pending_ask(&self) -> Option<String> {
        self.pending_ask
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    #[cfg(test)]
    pub fn peek_pending_ask(&self) -> Option<String> {
        self.pending_ask
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Portrait / tray Comment now chip gate (SHE-20) — pure over UI state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentNowUiDecision {
    /// Pause is on — refuse and show Unpause copy.
    RefusePaused,
    /// No API key — open Settings, do not queue force-speak.
    OpenSettingsMissingKey,
    /// Queue `force_speak` for the next allowlisted decide turn.
    QueueForceSpeak,
}

/// Decide what the Comment now control should do before touching the decide loop.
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

/// Whether the decide loop may start an outbound capture+network turn.
///
/// Ground rule: off-allowlist or paused ⇒ no capture and no network.
/// Live loop capture + model calls must go through [`attempt_outbound_turn`],
/// which consults this gate (never a duplicated pause/allowlist check).
pub fn may_run_outbound_turn(paused: bool, allowlisted: bool) -> bool {
    !paused && allowlisted
}

/// Privacy shown after an automatic judge turn ends.
///
/// `Sending` is only for the in-flight request. Every exit restores Paused,
/// Watching, or Idle.
pub fn privacy_after_auto_judge_exit(paused: bool, allowlisted: bool) -> PrivacyStatus {
    if paused {
        PrivacyStatus::Paused
    } else if allowlisted {
        PrivacyStatus::Watching
    } else {
        PrivacyStatus::Idle
    }
}

/// Whether the live loop should skip this poll due to error/permission cooldown.
/// Comment now (`force_speak`) bypasses cooldown.
pub fn cooldown_blocks_poll(
    force_speak: bool,
    cooldown_until: Option<Instant>,
    now: Instant,
) -> bool {
    !force_speak && cooldown_until.is_some_and(|t| now < t)
}

/// Result of one privacy-gated capture + optional model call.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum OutboundTurnOutcome {
    /// Shared privacy gate refused — capture and brain were not invoked.
    BlockedByPrivacyGate,
    /// Capture ran but returned no frame.
    NoFrame,
    CaptureFailed(CaptureError),
    Decided {
        decision: SpeakDecision,
        reply: Option<SherpaReply>,
        frame: CaptureFrame,
    },
    DecideFailed(String),
}

/// Live-loop outbound path: every capture and every model call goes through
/// [`may_run_outbound_turn`] before running.
///
/// `paused` / `allowlisted` are re-read via `is_paused` before capture and again
/// before the brain call so a mid-poll Pause cannot race past the gate.
pub fn attempt_outbound_turn(
    is_paused: &dyn Fn() -> bool,
    allowlisted: bool,
    backend: &dyn CaptureBackend,
    decide: &DecideFn<'_>,
) -> OutboundTurnOutcome {
    attempt_outbound_turn_for_pid(is_paused, allowlisted, backend, decide, None)
}

pub fn attempt_outbound_turn_for_pid(
    is_paused: &dyn Fn() -> bool,
    allowlisted: bool,
    backend: &dyn CaptureBackend,
    decide: &DecideFn<'_>,
    editor_pid: Option<i32>,
) -> OutboundTurnOutcome {
    if !may_run_outbound_turn(is_paused(), allowlisted) {
        return OutboundTurnOutcome::BlockedByPrivacyGate;
    }

    let captured = match editor_pid {
        Some(pid) => backend.capture_allowlisted_pid(pid),
        None => backend.capture_allowlisted_frontmost(),
    };
    let frame = match captured {
        Ok(Some(frame)) => frame,
        Ok(None) => return OutboundTurnOutcome::NoFrame,
        Err(err) => return OutboundTurnOutcome::CaptureFailed(err),
    };

    if !may_run_outbound_turn(is_paused(), allowlisted) {
        return OutboundTurnOutcome::BlockedByPrivacyGate;
    }

    match decide(&frame) {
        Ok((decision, reply)) => OutboundTurnOutcome::Decided {
            decision,
            reply,
            frame,
        },
        Err(err) => OutboundTurnOutcome::DecideFailed(err),
    }
}

/// Decide-loop step after cadence yields a trigger: consult interrupt level, then
/// optionally run the outbound capture + classifier path.
///
/// Returns `None` when interrupt suppresses the turn (no capture, no network).
/// Ask Sherpa / `force_speak` always proceeds.
pub fn continue_after_cadence_trigger(
    force_speak: bool,
    interrupt: crate::prefs::InterruptLevel,
    trigger: crate::cadence::Trigger,
    is_paused: &dyn Fn() -> bool,
    allowlisted: bool,
    backend: &dyn CaptureBackend,
    decide: &DecideFn<'_>,
) -> Option<OutboundTurnOutcome> {
    if !interrupt.allows_coach_decide(force_speak, trigger) {
        return None;
    }
    Some(attempt_outbound_turn(
        is_paused,
        allowlisted,
        backend,
        decide,
    ))
}

const PERMISSION_BACKOFF: Duration = Duration::from_secs(90);
const TRANSIENT_ERROR_BACKOFF: Duration = Duration::from_secs(60);

pub fn spawn(
    handle: AppHandle<State>,
    flags: Arc<ControlFlags>,
    attention: AttentionOverlay,
    settings: SettingsBridge,
) {
    std::thread::Builder::new()
        .name("sherpa-decide".into())
        .spawn(move || run_loop(handle, flags, attention, settings))
        .ok();
    eprintln!("sherpa: thread sherpa-decide started");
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

    crate::activity::install_live();
    let started = Instant::now();
    let mut engine =
        crate::activity::ActivityEngine::new(crate::activity::ActivityConfig::default());
    let mut pause_cleared = false;
    let mut first_turn = true;
    let mut missing_key_notice = crate::activity::AutoMissingKeyNotice::default();
    let mut last_debug_app: Option<String> = None;
    let mut last_debug_allowlisted = false;

    loop {
        if !first_turn {
            let mut timeout = engine
                .next_deadline_ms()
                .map(Duration::from_millis)
                .unwrap_or(Duration::from_secs(30));
            if engine.watching_error_title() {
                timeout = timeout.min(crate::cadence::ERROR_IDLE);
            }
            let _wake = crate::activity::wait_wake(timeout);
        }
        first_turn = false;
        let now = Instant::now();
        let now_ms = now.duration_since(started).as_millis() as u64;

        if flags.paused() {
            attention.clear();
            speech::speaker().stop();
            cadence.reset_focus();
            last_raised_bundle = None;
            crate::activity::set_input_paused(true);
            crate::activity::discard_queued_live();
            if !pause_cleared {
                crate::activity::ingest_live(
                    &mut engine,
                    now_ms,
                    crate::activity::ActivityEvent::Pause(true),
                );
                crate::activity::clear_live_buffer();
                pause_cleared = true;
            }
            set_status(&handle, &mut last_status_key, PrivacyStatus::Paused, None);
            publish_debug(
                &handle,
                &engine,
                &flags,
                last_debug_app.as_deref(),
                last_debug_allowlisted,
                now_ms,
            );
            continue;
        }
        if pause_cleared || crate::activity::input_paused() {
            // Drop anything queued in the pause window before resume can persist it.
            crate::activity::discard_queued_live();
            if pause_cleared {
                crate::activity::ingest_live(
                    &mut engine,
                    now_ms,
                    crate::activity::ActivityEvent::Pause(false),
                );
                pause_cleared = false;
            }
            crate::activity::set_input_paused(false);
        }

        let backend = PlatformCaptureBackend::with_halt_flags(flags.paused());
        let front = match backend.frontmost_app() {
            Ok(v) => v,
            Err(err) => {
                eprintln!("sherpa: frontmost probe failed: {err}");
                cadence.reset_focus();
                last_raised_bundle = None;
                crate::activity::discard_queued_live();
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
                last_debug_app = None;
                last_debug_allowlisted = false;
                publish_debug(&handle, &engine, &flags, None, false, now_ms);
                continue;
            }
        };

        let Some(front) = front else {
            cadence.reset_focus();
            last_raised_bundle = None;
            crate::activity::discard_queued_live();
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            last_debug_app = None;
            last_debug_allowlisted = false;
            publish_debug(&handle, &engine, &flags, None, false, now_ms);
            continue;
        };

        // Privacy gate reads the live allowlist from the SQLite state store.
        crate::store::refresh_live_allowlist_from_store();
        let allowed_front = is_allowed(&front.bundle_id);
        engine.set_secure_input(crate::activity::secure_input_enabled());
        crate::activity::ingest_focus_then_queued_live(
            &mut engine,
            now_ms,
            crate::activity::ActivityEvent::Focus {
                bundle_id: front.bundle_id.clone(),
                title: front.window_title.clone(),
                pid: front.pid,
                allowlisted: allowed_front.is_some(),
            },
        );
        crate::activity::ingest_live(&mut engine, now_ms, crate::activity::ActivityEvent::Tick);
        last_debug_app = Some(
            allowed_front
                .as_ref()
                .map(|app| app.display_name.clone())
                .unwrap_or_else(|| front.name.clone()),
        );
        last_debug_allowlisted = allowed_front.is_some();
        publish_debug(
            &handle,
            &engine,
            &flags,
            last_debug_app.as_deref(),
            last_debug_allowlisted,
            now_ms,
        );
        if let Some(pid) = front.pid
            && allowed_front.is_some()
        {
            crate::activity::watch_editor_pid(pid);
        }
        let ask_waiting = flags.force_speak_pending();
        let mut ask_editor_pid: Option<i32> = None;
        let allowed = if let Some(app) = allowed_front {
            app
        } else if ask_waiting {
            // Focusing Sherpa to Ask must not stall: capture the last allowlisted editor.
            let pid_slot = Arc::new(Mutex::new(None));
            {
                let slot = Arc::clone(&pid_slot);
                handle.update(move |s, _| {
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = s.last_editor_pid;
                });
            }
            let pid = pid_slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .to_owned();
            let Some(pid) = pid.filter(|p| *p > 0) else {
                let _ = flags.take_force_speak();
                handle.update(|s, _| {
                    s.set_notice("Focus an allowed editor, then Ask Sherpa.");
                });
                continue;
            };
            ask_editor_pid = Some(pid);
            let label_slot = Arc::new(Mutex::new(String::from("Editor")));
            {
                let slot = Arc::clone(&label_slot);
                handle.update(move |s, _| {
                    if let Some(name) = s.last_frontmost.clone() {
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) = name;
                    }
                });
            }
            let label = label_slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            crate::capture::AllowedApp::new(label, "ask.remembered.editor")
        } else {
            cadence.reset_focus();
            last_raised_bundle = None;
            set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            continue;
        };

        // Allowlisted editor just became (or switched to) frontmost → raise portrait
        // without stealing key focus from the editor (orderFrontRegardless).
        if ask_editor_pid.is_none()
            && last_raised_bundle.as_deref() != Some(allowed.bundle_id.as_str())
        {
            last_raised_bundle = Some(allowed.bundle_id.clone());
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
                Some(allowed.display_name.as_str()),
            );
            let notice_key = format!("{privacy:?}:{}", perm.hint());
            if permission_notice_key != notice_key {
                permission_notice_key = notice_key;
                let hint = perm.hint().to_string();
                handle.update(|s, _| {
                    s.set_notice(hint);
                });
                // Open Settings once when we enter the mismatch repair path.
                if matches!(privacy, PrivacyStatus::PermissionMismatch) {
                    capture::open_screen_recording_settings();
                }
            }
            cooldown_until = Some(now + PERMISSION_BACKOFF);
            engine.discard_pending();
            publish_debug(
                &handle,
                &engine,
                &flags,
                last_debug_app.as_deref(),
                true,
                now_ms,
            );
            continue;
        }
        permission_notice_key.clear();
        missing_key_notice.note_key_present(secrets::resolve_api_key().is_some());

        set_status(
            &handle,
            &mut last_status_key,
            PrivacyStatus::Watching,
            Some(allowed.display_name.as_str()),
        );

        // Remember the allowlisted editor pid for Show line (Sherpa may become frontmost).
        // Do not overwrite it with Sherpa's pid while Ask is capturing the remembered editor.
        if ask_editor_pid.is_none() {
            let pid = front.pid;
            let app_label = allowed.display_name.clone();
            let title = front.window_title.clone();
            handle.update(move |s, _| {
                s.last_editor_pid = pid;
                s.last_frontmost = Some(app_label.clone());
                s.consider_place_from_capture(&app_label, title.as_deref());
            });
        }

        // Ask Sherpa / force-speak bypasses the rate-limit wait (still needs allowlisted focus).
        let force_speak = flags.take_force_speak();
        if cooldown_blocks_poll(force_speak, cooldown_until, now) {
            engine.discard_pending();
            continue;
        }

        let interrupt = crate::prefs::interrupt_level();
        if !force_speak {
            // Observe focus for rate-limit bookkeeping only. Speak-up waits for a judged batch.
            let snap = FocusSnapshot {
                bundle_id: front.bundle_id.clone(),
                window_title: front.window_title.clone(),
            };
            let _ = cadence.observe(now, snap);
            judge_closed_batches(
                &handle,
                &flags,
                &attention,
                &mut engine,
                interrupt,
                &allowed,
                front.window_title.as_deref(),
                now,
                now_ms,
                &mut last_status_key,
                &mut cooldown_until,
                &mut missing_key_notice,
            );
            publish_debug(
                &handle,
                &engine,
                &flags,
                last_debug_app.as_deref(),
                true,
                now_ms,
            );
            continue;
        }

        eprintln!("sherpa: Ask Sherpa / force-speak requested");
        let trigger = crate::cadence::Trigger::FocusEnteredAllowlist;
        eprintln!("sherpa: cadence trigger={trigger:?} force_speak={force_speak}");

        // Ask Sherpa always runs.
        if !interrupt.allows_coach_decide(force_speak, trigger) {
            continue;
        }

        let Some(api_key) = secrets::resolve_api_key() else {
            // Visible failure: Watching + idle Sherpa card looked "broken" when the key was
            // missing (stale .app / .env not loaded). Surface it in Sherpa's card + open Settings.
            eprintln!("sherpa: cadence fired but no API key (Keychain or .env)");
            settings.open();
            handle.update(|s, _| {
                s.api_key_source = secrets::api_key_source();
                s.api_key_present = s.api_key_source.is_some();
                s.set_notice(crate::ui::ASK_MISSING_KEY);
            });
            cadence.note_decide_attempted(now);
            continue;
        };

        set_status(
            &handle,
            &mut last_status_key,
            PrivacyStatus::Sending,
            Some(allowed.display_name.as_str()),
        );

        // Shared privacy gate — capture + model call only if still live + allowlisted.
        let flags_for_gate = Arc::clone(&flags);
        let is_paused = move || flags_for_gate.paused();
        let brain = harness::brain(api_key);
        let user_question = flags.take_pending_ask();
        let your_place_slot = Arc::new(Mutex::new(String::new()));
        {
            let slot = Arc::clone(&your_place_slot);
            handle.update(move |s, _| {
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = s.your_place().to_string();
            });
        }
        let your_place = your_place_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let decide = move |frame: &CaptureFrame| {
            let data_url = frame.data_url();
            brain.decide_and_maybe_comment(
                &data_url,
                frame.app.display_name.as_str(),
                frame.window_title.as_deref(),
                force_speak,
                user_question.as_deref(),
                if your_place.is_empty() {
                    None
                } else {
                    Some(your_place.as_str())
                },
            )
        };

        let outbound = if let Some(pid) = ask_editor_pid {
            attempt_outbound_turn_for_pid(&is_paused, true, &backend, &decide, Some(pid))
        } else {
            match continue_after_cadence_trigger(
                force_speak,
                interrupt,
                trigger,
                &is_paused,
                true,
                &backend,
                &decide,
            ) {
                Some(outcome) => outcome,
                None => continue,
            }
        };

        match outbound {
            OutboundTurnOutcome::BlockedByPrivacyGate => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                attention.clear();
                speech::speaker().stop();
                cadence.reset_focus();
                last_raised_bundle = None;
                let privacy = if flags.paused() {
                    PrivacyStatus::Paused
                } else {
                    PrivacyStatus::Idle
                };
                set_status(&handle, &mut last_status_key, privacy, None);
            }
            OutboundTurnOutcome::CaptureFailed(CaptureError::NotAllowlisted)
            | OutboundTurnOutcome::CaptureFailed(CaptureError::Halted) => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                cadence.reset_focus();
                set_status(&handle, &mut last_status_key, PrivacyStatus::Idle, None);
            }
            OutboundTurnOutcome::CaptureFailed(CaptureError::PermissionDenied) => {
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
                    Some(allowed.display_name.as_str()),
                );
                let hint = perm.hint().to_string();
                handle.update(move |s, _| {
                    s.set_notice(hint);
                });
                cooldown_until = Some(now + PERMISSION_BACKOFF);
            }
            OutboundTurnOutcome::CaptureFailed(err) => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                eprintln!("sherpa: capture failed: {err}");
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::Watching,
                    Some(allowed.display_name.as_str()),
                );
                handle.update(|s, _| {
                    s.set_notice(crate::ui::CAPTURE_FAILED);
                });
            }
            OutboundTurnOutcome::NoFrame => {
                requeue_force_speak_after_capture_failure(&flags, force_speak);
                set_status(
                    &handle,
                    &mut last_status_key,
                    PrivacyStatus::Watching,
                    Some(allowed.display_name.as_str()),
                );
                handle.update(|s, _| {
                    s.set_notice(crate::ui::CAPTURE_FAILED);
                });
            }
            OutboundTurnOutcome::Decided {
                decision,
                reply,
                frame,
            } => {
                if let Some(reply) = reply.as_ref()
                    && let (Some(region), Some(bounds)) = (reply.attention, frame.window_bounds)
                {
                    let ring = region.on_window(bounds);
                    attention.highlight(ring);
                    handle.update(move |s, _| {
                        s.ix.last_ring = Some(ring);
                    });
                }

                match decision {
                    SpeakDecision::Speak { situation, .. } => {
                        let label = frame.app.display_name.to_string();
                        let context = match frame.window_title.as_deref() {
                            Some(title) if !title.trim().is_empty() => {
                                format!("{label} · {title}")
                            }
                            _ => label.clone(),
                        };
                        let has_attention = reply.as_ref().and_then(|r| r.attention).is_some();
                        let edit = reply.as_ref().and_then(|r| r.edit.clone());
                        let text = reply
                            .as_ref()
                            .map(|r| r.comment.clone())
                            .filter(|c| !c.is_empty())
                            .unwrap_or_else(|| "(no comment text)".into());
                        // TTS / `say` deferred to v2 — Sherpa card text is the surface.
                        speech::speaker().stop();
                        let spoken = text.clone();
                        let asked = force_speak;
                        let situation_for_tag = situation.clone();
                        handle.update(move |s, _| {
                            s.privacy = PrivacyStatus::Watching;
                            s.last_frontmost = Some(label);
                            let tag = crate::interactions::SpeakTag::from_speak(
                                &situation_for_tag,
                                has_attention,
                                asked,
                            );
                            if let Some(proposal) = edit {
                                // Production edit-request UI — Allow is the only write path.
                                let history_body = if spoken.is_empty() {
                                    proposal.rationale.clone()
                                } else {
                                    spoken
                                };
                                s.push_history_tagged(context, history_body, has_attention, tag);
                                s.offer_edit_request(proposal);
                            } else {
                                s.push_history_tagged(context, spoken, has_attention, tag);
                            }
                            s.api_key_source = secrets::api_key_source();
                            s.api_key_present = s.api_key_source.is_some();
                        });
                        eprintln!("sherpa: spoke ({situation:?}): {text}");
                    }
                    SpeakDecision::Skip { reason, .. } => {
                        let reason = reason.clone();
                        eprintln!("sherpa: decisions skip ({reason})");
                        // Always refresh the Sherpa card so Skip isn't mistaken for a dead loop.
                        handle.update(move |s, _| {
                            s.set_notice("Watching — quiet. Ask Sherpa if you want a take.");
                            s.api_key_source = secrets::api_key_source();
                            s.api_key_present = s.api_key_source.is_some();
                        });
                        set_status(
                            &handle,
                            &mut last_status_key,
                            PrivacyStatus::Watching,
                            Some(allowed.display_name.as_str()),
                        );
                    }
                }
                cadence.note_decide_attempted(now);
            }
            OutboundTurnOutcome::DecideFailed(err) => {
                eprintln!("sherpa: decide turn failed: {err}");
                let lower = err.to_ascii_lowercase();
                let msg = if lower.contains("network")
                    || lower.contains("timeout")
                    || lower.contains("connect")
                    || lower.contains("openai")
                    || lower.contains("dns")
                    || lower.contains("http")
                {
                    crate::ui::NETWORK_FAILED.to_string()
                } else {
                    crate::ui::REQUEST_FAILED.to_string()
                };
                handle.update(move |s, _| {
                    s.privacy = PrivacyStatus::Watching;
                    s.set_notice(msg);
                });
                last_status_key.clear();
                cooldown_until = Some(Instant::now() + TRANSIENT_ERROR_BACKOFF);
            }
        }
    }
}

/// Screenshot + sidecar judge for closed batches. Capture happens only when a
/// batch is judged. Focus changes never enter this path on their own.
#[allow(clippy::too_many_arguments)]
fn judge_closed_batches(
    handle: &AppHandle<State>,
    flags: &Arc<ControlFlags>,
    attention: &AttentionOverlay,
    engine: &mut crate::activity::ActivityEngine,
    interrupt: crate::prefs::InterruptLevel,
    allowed: &crate::capture::AllowedApp,
    window_title: Option<&str>,
    now: Instant,
    now_ms: u64,
    last_status_key: &mut String,
    cooldown_until: &mut Option<Instant>,
    missing_key_notice: &mut crate::activity::AutoMissingKeyNotice,
) {
    let secure_input = crate::activity::secure_input_enabled() || engine.secure_input();
    let focused_bundle = engine.focused_bundle().map(str::to_string);
    let plan = crate::activity::plan_auto_judge(
        engine,
        interrupt,
        now_ms,
        &crate::activity::AutoJudgeEnv {
            paused: flags.paused(),
            secure_input,
            blocked: false,
            focused_bundle,
        },
    );
    let Some(batch) = plan.batch else {
        return;
    };
    if !plan.capture {
        return;
    }

    let api_key = secrets::resolve_api_key();
    missing_key_notice.note_key_present(api_key.is_some());
    let Some(api_key) = api_key else {
        eprintln!("sherpa: judged batch ready but no API key (Keychain or .env)");
        debug_assert!(!crate::activity::auto_missing_key_opens_settings());
        if missing_key_notice.take_notice() {
            handle.update(|s, _| {
                s.api_key_source = secrets::api_key_source();
                s.api_key_present = s.api_key_source.is_some();
                s.set_notice(crate::ui::ASK_MISSING_KEY);
            });
        }
        return;
    };

    let backend = PlatformCaptureBackend::with_halt_flags(flags.paused());
    let flags_for_gate = Arc::clone(flags);
    let is_paused = move || flags_for_gate.paused();
    engine.set_secure_input(crate::activity::secure_input_enabled());
    let secure_now = engine.secure_input();
    if !may_run_outbound_turn(is_paused(), true)
        || !crate::activity::may_auto_capture_or_send(is_paused(), secure_now)
    {
        restore_auto_judge_status(
            handle,
            last_status_key,
            flags,
            &backend,
            &batch.bundle_id,
            allowed.display_name.as_str(),
        );
        return;
    }
    let focused_before_capture = backend
        .frontmost_app()
        .ok()
        .flatten()
        .map(|front| front.bundle_id);
    if !focused_before_capture
        .as_deref()
        .is_some_and(|focused| crate::activity::screenshot_matches_batch(focused, &batch.bundle_id))
    {
        restore_auto_judge_status(
            handle,
            last_status_key,
            flags,
            &backend,
            &batch.bundle_id,
            allowed.display_name.as_str(),
        );
        return;
    }
    let frame = match backend.capture_allowlisted_frontmost() {
        Ok(Some(frame)) => frame,
        Ok(None) | Err(_) => {
            restore_auto_judge_status(
                handle,
                last_status_key,
                flags,
                &backend,
                &batch.bundle_id,
                allowed.display_name.as_str(),
            );
            return;
        }
    };
    if !crate::activity::screenshot_matches_batch(&frame.app.bundle_id, &batch.bundle_id) {
        restore_auto_judge_status(
            handle,
            last_status_key,
            flags,
            &backend,
            &batch.bundle_id,
            allowed.display_name.as_str(),
        );
        return;
    }
    engine.set_secure_input(crate::activity::secure_input_enabled());
    let secure_now = engine.secure_input();
    if !may_run_outbound_turn(is_paused(), true)
        || !crate::activity::may_auto_capture_or_send(is_paused(), secure_now)
    {
        restore_auto_judge_status(
            handle,
            last_status_key,
            flags,
            &backend,
            &batch.bundle_id,
            allowed.display_name.as_str(),
        );
        return;
    }

    let your_place_slot = Arc::new(Mutex::new(String::new()));
    {
        let slot = Arc::clone(&your_place_slot);
        handle.update(move |s, _| {
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = s.your_place().to_string();
        });
    }
    let your_place = your_place_slot
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let recent = crate::activity::recent_timeline_live(24);
    let brain = harness::brain(api_key);
    let image = frame.data_url();
    let place = if your_place.is_empty() {
        None
    } else {
        Some(your_place.as_str())
    };
    let presence = engine.presence();
    set_status(
        handle,
        last_status_key,
        PrivacyStatus::Sending,
        Some(allowed.display_name.as_str()),
    );
    match brain.judge_activity(&crate::harness::JudgeRequest {
        image_data_url: &image,
        batch_timeline: &batch.timeline,
        recent_timeline: &recent,
        app_label: allowed.display_name.as_str(),
        window_title: window_title.or(frame.window_title.as_deref()),
        presence: presence.wire(),
        your_place: place,
        coach_mode: crate::prefs::current().coach_mode,
    }) {
        Ok((judged, reply)) => {
            engine.set_secure_input(crate::activity::secure_input_enabled());
            let secure_after = engine.secure_input();
            let focused_after = backend
                .frontmost_app()
                .ok()
                .flatten()
                .map(|front| front.bundle_id);
            let outcome = crate::activity::apply_judge_result(
                engine,
                &crate::activity::AutoJudgeEnv {
                    paused: flags.paused(),
                    secure_input: secure_after,
                    blocked: false,
                    focused_bundle: focused_after.clone(),
                },
                &batch,
                interrupt,
                Some(&judged),
                now_ms,
            );
            if matches!(outcome, crate::activity::JudgeApplyOutcome::Dropped) {
                restore_auto_judge_status(
                    handle,
                    last_status_key,
                    flags,
                    &backend,
                    &batch.bundle_id,
                    allowed.display_name.as_str(),
                );
                return;
            }
            match outcome {
                crate::activity::JudgeApplyOutcome::Speak => {
                    crate::debug::note_judge_spoke(&judged.reason);
                }
                crate::activity::JudgeApplyOutcome::Quiet => {
                    crate::debug::note_judge_quiet(&judged.reason);
                }
                crate::activity::JudgeApplyOutcome::Failed => {
                    crate::debug::note_judge_error("judge failed");
                }
                crate::activity::JudgeApplyOutcome::Dropped => {}
            }
            if matches!(outcome, crate::activity::JudgeApplyOutcome::Speak) {
                if let Some(reply) = reply.as_ref()
                    && let (Some(region), Some(bounds)) = (reply.attention, frame.window_bounds)
                {
                    let ring = region.on_window(bounds);
                    attention.highlight(ring);
                    handle.update(move |s, _| {
                        s.ix.last_ring = Some(ring);
                    });
                }
                let label = frame.app.display_name.to_string();
                let context = match frame.window_title.as_deref() {
                    Some(title) if !title.trim().is_empty() => format!("{label} · {title}"),
                    _ => label.clone(),
                };
                let has_attention = reply.as_ref().and_then(|r| r.attention).is_some();
                let edit = reply.as_ref().and_then(|r| r.edit.clone());
                let text = reply
                    .as_ref()
                    .map(|r| r.comment.clone())
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| "(no comment text)".into());
                speech::speaker().stop();
                let spoken = text.clone();
                let speak_situation = crate::activity::speak_situation_for_tag(&judged);
                handle.update(move |s, _| {
                    s.privacy = PrivacyStatus::Watching;
                    s.last_frontmost = Some(label);
                    let tag = crate::interactions::SpeakTag::from_speak(
                        speak_situation,
                        has_attention,
                        false,
                    );
                    if let Some(proposal) = edit {
                        let history_body = if spoken.is_empty() {
                            proposal.rationale.clone()
                        } else {
                            spoken
                        };
                        s.push_history_tagged(context, history_body, has_attention, tag);
                        s.offer_edit_request(proposal);
                    } else {
                        s.push_history_tagged(context, spoken, has_attention, tag);
                    }
                    s.api_key_source = secrets::api_key_source();
                    s.api_key_present = s.api_key_source.is_some();
                });
                eprintln!("sherpa: spoke ({}): {text}", judged.activity);
                restore_auto_judge_status(
                    handle,
                    last_status_key,
                    flags,
                    &backend,
                    &batch.bundle_id,
                    allowed.display_name.as_str(),
                );
            } else {
                eprintln!(
                    "sherpa: judge quiet activity={} stuck={} reason={}",
                    judged.activity, judged.stuck, judged.reason
                );
                handle.update(|s, _| {
                    s.set_notice("Watching — quiet. Ask Sherpa if you want a take.");
                    s.api_key_source = secrets::api_key_source();
                    s.api_key_present = s.api_key_source.is_some();
                });
                restore_auto_judge_status(
                    handle,
                    last_status_key,
                    flags,
                    &backend,
                    &batch.bundle_id,
                    allowed.display_name.as_str(),
                );
            }
        }
        Err(err) => {
            engine.set_secure_input(crate::activity::secure_input_enabled());
            let secure_after = engine.secure_input();
            let focused_after = backend
                .frontmost_app()
                .ok()
                .flatten()
                .map(|front| front.bundle_id);
            let outcome = crate::activity::apply_judge_result(
                engine,
                &crate::activity::AutoJudgeEnv {
                    paused: flags.paused(),
                    secure_input: secure_after,
                    blocked: false,
                    focused_bundle: focused_after.clone(),
                },
                &batch,
                interrupt,
                None,
                now_ms,
            );
            *cooldown_until = Some(now + TRANSIENT_ERROR_BACKOFF);
            if matches!(outcome, crate::activity::JudgeApplyOutcome::Dropped) {
                restore_auto_judge_status(
                    handle,
                    last_status_key,
                    flags,
                    &backend,
                    &batch.bundle_id,
                    allowed.display_name.as_str(),
                );
                return;
            }
            crate::debug::note_judge_error(&err);
            eprintln!("sherpa: activity judge failed: {err}");
            handle.update(|s, _| {
                s.privacy = PrivacyStatus::Watching;
                s.set_notice(crate::ui::REQUEST_FAILED.to_string());
            });
            *last_status_key = String::new();
            restore_auto_judge_status(
                handle,
                last_status_key,
                flags,
                &backend,
                &batch.bundle_id,
                allowed.display_name.as_str(),
            );
            *cooldown_until = Some(now + TRANSIENT_ERROR_BACKOFF);
        }
    }
}

fn restore_auto_judge_status(
    handle: &AppHandle<State>,
    last_status_key: &mut String,
    flags: &ControlFlags,
    backend: &PlatformCaptureBackend,
    batch_bundle: &str,
    allowed_name: &str,
) {
    let paused = flags.paused();
    let on_batch = backend
        .frontmost_app()
        .ok()
        .flatten()
        .is_some_and(|front| {
            crate::activity::screenshot_matches_batch(&front.bundle_id, batch_bundle)
        });
    let privacy = privacy_after_auto_judge_exit(paused, on_batch);
    let app = (privacy == PrivacyStatus::Watching).then_some(allowed_name);
    set_status(handle, last_status_key, privacy, app);
}

/// Pause forgets the editor. Leaving it for Sherpa or another app keeps the pid
/// so Ask and Show line still target that editor.
pub(crate) fn apply_privacy_to_editor_memory(
    paused: bool,
    privacy: PrivacyStatus,
    app: Option<&str>,
    last_frontmost: &mut Option<String>,
    last_editor_pid: &mut Option<i32>,
) {
    if paused || matches!(privacy, PrivacyStatus::Paused) {
        *last_frontmost = None;
        *last_editor_pid = None;
        return;
    }
    if let Some(name) = app {
        *last_frontmost = Some(name.to_string());
    } else if !matches!(
        privacy,
        PrivacyStatus::NeedsPermission | PrivacyStatus::PermissionMismatch
    ) {
        *last_frontmost = None;
    }
}

fn publish_debug(
    handle: &AppHandle<State>,
    engine: &crate::activity::ActivityEngine,
    flags: &ControlFlags,
    focused_app: Option<&str>,
    allowlisted: bool,
    now_ms: u64,
) {
    let snap = crate::debug::from_live(
        engine,
        focused_app,
        allowlisted,
        flags.paused(),
        crate::prefs::interrupt_level(),
        now_ms,
        crate::debug::last_judge(),
    );
    crate::debug::publish(snap.clone());
    handle.update(move |s, _| {
        // `--scene debug` keeps the still fixture; live runs always take the snapshot.
        if s.debug_preview {
            return;
        }
        s.debug = snap;
    });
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
            apply_privacy_to_editor_memory(
                true,
                PrivacyStatus::Paused,
                None,
                &mut s.last_frontmost,
                &mut s.last_editor_pid,
            );
            return;
        }
        s.privacy = privacy;
        apply_privacy_to_editor_memory(
            false,
            privacy,
            app_owned.as_deref(),
            &mut s.last_frontmost,
            &mut s.last_editor_pid,
        );
    });
}

#[cfg(test)]
mod tests {
    //! Features: F5, F11, SHE-20 (Comment now).
    use super::*;
    use crate::capture::allowlist::AllowedApp;
    use crate::capture::backend::FrontmostApp;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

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
    fn auto_judge_pause_exit_leaves_paused_not_sending() {
        let status = privacy_after_auto_judge_exit(true, true);
        assert_eq!(status, PrivacyStatus::Paused);
        assert_ne!(status, PrivacyStatus::Sending);
    }

    #[test]
    fn auto_judge_secure_or_watch_exit_leaves_watching_not_sending() {
        let status = privacy_after_auto_judge_exit(false, true);
        assert_eq!(status, PrivacyStatus::Watching);
        assert_ne!(status, PrivacyStatus::Sending);
    }

    #[test]
    fn auto_judge_focus_change_exit_leaves_idle_not_sending() {
        let status = privacy_after_auto_judge_exit(false, false);
        assert_eq!(status, PrivacyStatus::Idle);
        assert_ne!(status, PrivacyStatus::Sending);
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
        let now = Instant::now();
        let until = Some(now + Duration::from_secs(60));
        assert!(
            !cooldown_blocks_poll(true, until, now),
            "force_speak must bypass the live-loop cooldown helper"
        );
        assert!(
            cooldown_blocks_poll(false, until, now),
            "without force_speak an active cooldown must block"
        );
        assert!(!cooldown_blocks_poll(
            false,
            until,
            now + Duration::from_secs(61)
        ));
        assert!(!cooldown_blocks_poll(false, None, now));
    }

    /// Counting capture used to prove the live outbound path never images when gated.
    struct CountingCapture {
        paused: bool,
        front: Option<FrontmostApp>,
        frame: Option<CaptureFrame>,
        captures: AtomicUsize,
    }

    impl CaptureBackend for CountingCapture {
        fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError> {
            Ok(self.front.clone())
        }

        fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError> {
            self.captures.fetch_add(1, Ordering::SeqCst);
            if self.paused {
                return Err(CaptureError::Halted);
            }
            let Some(front) = &self.front else {
                return Ok(None);
            };
            if is_allowed(&front.bundle_id).is_none() {
                return Err(CaptureError::NotAllowlisted);
            }
            Ok(self.frame.clone())
        }

        fn capture_allowlisted_pid(&self, pid: i32) -> Result<Option<CaptureFrame>, CaptureError> {
            // Remembered editor capture ignores current frontmost (Ask while Sherpa is focused).
            self.captures.fetch_add(1, Ordering::SeqCst);
            if self.paused {
                return Err(CaptureError::Halted);
            }
            if pid != 4242 {
                return Err(CaptureError::NotAllowlisted);
            }
            Ok(self.frame.clone())
        }
    }

    struct CountingBrain {
        calls: AtomicUsize,
        last_force: Mutex<Option<bool>>,
    }

    impl CountingBrain {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                last_force: Mutex::new(None),
            }
        }
    }

    fn zed_app() -> AllowedApp {
        AllowedApp::new("Zed", "dev.zed.Zed")
    }

    fn tiny_frame() -> CaptureFrame {
        CaptureFrame {
            app: zed_app(),
            window_title: Some("main.rs".into()),
            image_bytes: vec![0x89, 0x50, 0x4E, 0x47],
            mime: "image/png",
            window_bounds: None,
        }
    }

    fn zed_front() -> FrontmostApp {
        FrontmostApp {
            bundle_id: "dev.zed.Zed".into(),
            name: "Zed".into(),
            window_title: Some("main.rs".into()),
            pid: Some(1),
        }
    }

    fn run_live_outbound_path(
        paused: bool,
        allowlisted: bool,
        backend: &CountingCapture,
        brain: &CountingBrain,
    ) -> OutboundTurnOutcome {
        let is_paused = || paused;
        let decide = |frame: &CaptureFrame| {
            brain.calls.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut slot) = brain.last_force.lock() {
                *slot = Some(false);
            }
            let _ = frame;
            Ok((
                SpeakDecision::Skip {
                    reason: "test".into(),
                    highlight: false,
                },
                None::<SherpaReply>,
            ))
        };
        attempt_outbound_turn(&is_paused, allowlisted, backend, &decide)
    }

    #[test]
    fn live_loop_outbound_path_no_capture_or_model_when_paused() {
        let backend = CountingCapture {
            paused: false, // even if capture would succeed, gate must win first
            front: Some(zed_front()),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();
        let outcome = run_live_outbound_path(true, true, &backend, &brain);
        assert!(matches!(outcome, OutboundTurnOutcome::BlockedByPrivacyGate));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 0);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn live_loop_outbound_path_no_capture_or_model_when_off_allowlist() {
        let backend = CountingCapture {
            paused: false,
            front: Some(FrontmostApp {
                bundle_id: "com.apple.Safari".into(),
                name: "Safari".into(),
                window_title: Some("news".into()),
                pid: Some(2),
            }),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();
        let outcome = run_live_outbound_path(false, false, &backend, &brain);
        assert!(matches!(outcome, OutboundTurnOutcome::BlockedByPrivacyGate));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 0);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 0);
    }

    fn run_after_trigger(
        force_speak: bool,
        interrupt: crate::prefs::InterruptLevel,
        trigger: crate::cadence::Trigger,
        backend: &CountingCapture,
        brain: &CountingBrain,
    ) -> Option<OutboundTurnOutcome> {
        let is_paused = || false;
        let decide = |frame: &CaptureFrame| {
            brain.calls.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut slot) = brain.last_force.lock() {
                *slot = Some(force_speak);
            }
            let _ = frame;
            Ok((
                SpeakDecision::Skip {
                    reason: "test-classifier".into(),
                    highlight: false,
                },
                None::<SherpaReply>,
            ))
        };
        continue_after_cadence_trigger(
            force_speak,
            interrupt,
            trigger,
            &is_paused,
            true,
            backend,
            &decide,
        )
    }

    #[test]
    fn decide_loop_honors_interrupt_level_unless_force_speak() {
        use crate::cadence::Trigger;
        use crate::prefs::InterruptLevel;

        let backend = CountingCapture {
            paused: false,
            front: Some(zed_front()),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();

        // Proactive trigger under Only when asked → no capture, no classifier.
        let suppressed = run_after_trigger(
            false,
            InterruptLevel::OnlyWhenAsked,
            Trigger::IdleAfterErrorHint,
            &backend,
            &brain,
        );
        assert!(
            suppressed.is_none(),
            "interrupt must suppress outbound before capture/classifier"
        );
        assert_eq!(backend.captures.load(Ordering::SeqCst), 0);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 0);

        // Same trigger with Ask Sherpa / force_speak → capture + classifier run.
        let forced = run_after_trigger(
            true,
            InterruptLevel::OnlyWhenAsked,
            Trigger::IdleAfterErrorHint,
            &backend,
            &brain,
        );
        assert!(matches!(forced, Some(OutboundTurnOutcome::Decided { .. })));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 1);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            *brain.last_force.lock().unwrap_or_else(|e| e.into_inner()),
            Some(true)
        );

        // Focus changes never auto-speak, even on the broader interrupt.
        let focused = run_after_trigger(
            false,
            InterruptLevel::AlsoWhenIErr,
            Trigger::FocusEnteredAllowlist,
            &backend,
            &brain,
        );
        assert!(
            focused.is_none(),
            "focus must not fire a decide on its own"
        );
        assert_eq!(backend.captures.load(Ordering::SeqCst), 1);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn live_loop_outbound_path_captures_and_calls_model_when_allowed() {
        let backend = CountingCapture {
            paused: false,
            front: Some(zed_front()),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();
        let outcome = run_live_outbound_path(false, true, &backend, &brain);
        assert!(matches!(outcome, OutboundTurnOutcome::Decided { .. }));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 1);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ask_while_sherpa_focused_captures_remembered_editor_pid() {
        let backend = CountingCapture {
            paused: false,
            front: Some(FrontmostApp {
                bundle_id: crate::capture::permission::SHERPA_BUNDLE_ID.into(),
                name: "Sherpa".into(),
                window_title: None,
                pid: Some(9),
            }),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();
        let is_paused = || false;
        let decide = |frame: &CaptureFrame| {
            brain.calls.fetch_add(1, Ordering::SeqCst);
            let _ = frame;
            Ok((
                SpeakDecision::Skip {
                    reason: "test".into(),
                    highlight: false,
                },
                None::<SherpaReply>,
            ))
        };
        // Current frontmost is Sherpa, so frontmost capture would refuse.
        let frontmost = attempt_outbound_turn(&is_paused, false, &backend, &decide);
        assert!(matches!(
            frontmost,
            OutboundTurnOutcome::BlockedByPrivacyGate
        ));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 0);

        let outcome =
            attempt_outbound_turn_for_pid(&is_paused, true, &backend, &decide, Some(4242));
        assert!(matches!(outcome, OutboundTurnOutcome::Decided { .. }));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 1);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ask_after_sherpa_focus_poll_still_captures_remembered_editor() {
        let mut last_frontmost = None;
        let mut last_editor_pid = None;

        apply_privacy_to_editor_memory(
            false,
            PrivacyStatus::Watching,
            Some("Zed"),
            &mut last_frontmost,
            &mut last_editor_pid,
        );
        last_editor_pid = Some(4242);

        // Sherpa focused, no Ask, for one poll: Idle must keep the editor pid.
        apply_privacy_to_editor_memory(
            false,
            PrivacyStatus::Idle,
            None,
            &mut last_frontmost,
            &mut last_editor_pid,
        );
        assert_eq!(last_editor_pid, Some(4242));
        assert_eq!(
            crate::editor_bridge::jump_preflight(crate::editor_bridge::JumpContext::new(
                false,
                last_editor_pid
            )),
            Ok(4242)
        );

        let backend = CountingCapture {
            paused: false,
            front: Some(FrontmostApp {
                bundle_id: crate::capture::permission::SHERPA_BUNDLE_ID.into(),
                name: "Sherpa".into(),
                window_title: None,
                pid: Some(9),
            }),
            frame: Some(tiny_frame()),
            captures: AtomicUsize::new(0),
        };
        let brain = CountingBrain::new();
        let is_paused = || false;
        let decide = |frame: &CaptureFrame| {
            brain.calls.fetch_add(1, Ordering::SeqCst);
            let _ = frame;
            Ok((
                SpeakDecision::Skip {
                    reason: "test".into(),
                    highlight: false,
                },
                None::<SherpaReply>,
            ))
        };
        let outcome = attempt_outbound_turn_for_pid(
            &is_paused,
            true,
            &backend,
            &decide,
            last_editor_pid,
        );
        assert!(matches!(outcome, OutboundTurnOutcome::Decided { .. }));
        assert_eq!(backend.captures.load(Ordering::SeqCst), 1);
        assert_eq!(brain.calls.load(Ordering::SeqCst), 1);

        apply_privacy_to_editor_memory(
            true,
            PrivacyStatus::Paused,
            None,
            &mut last_frontmost,
            &mut last_editor_pid,
        );
        assert_eq!(last_editor_pid, None);
        assert!(
            crate::editor_bridge::jump_preflight(crate::editor_bridge::JumpContext::new(
                true,
                last_editor_pid
            ))
            .is_err()
        );
    }
}
