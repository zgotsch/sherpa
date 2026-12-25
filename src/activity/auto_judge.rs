//! Automatic screenshot + judge gating for closed activity batches.

use super::batch::ClosedBatch;
use super::engine::ActivityEngine;
use super::judge::ActivityJudge;
use super::speak::{ladder_allows_speak, should_judge_batch};
use crate::prefs::InterruptLevel;

/// Live-loop conditions around an automatic judge.
#[derive(Debug, Clone)]
pub struct AutoJudgeEnv {
    pub paused: bool,
    pub secure_input: bool,
    pub blocked: bool,
    pub focused_bundle: Option<String>,
}

/// What the live loop may do with pending closed batches.
#[derive(Debug, Clone)]
pub struct AutoJudgePlan {
    pub batch: Option<ClosedBatch>,
    pub capture: bool,
}

impl AutoJudgePlan {
    fn skip() -> Self {
        Self {
            batch: None,
            capture: false,
        }
    }
}

/// Drain pending batches and pick the newest eligible one for the focused app.
/// Blocked, paused, and secure-input turns discard pending work. Secure input never captures.
pub fn plan_auto_judge(
    engine: &mut ActivityEngine,
    interrupt: InterruptLevel,
    now_ms: u64,
    env: &AutoJudgeEnv,
) -> AutoJudgePlan {
    if env.paused || env.blocked || env.secure_input {
        engine.discard_pending();
        return AutoJudgePlan::skip();
    }
    let closed = engine.drain_closed();
    if closed.is_empty() {
        return AutoJudgePlan::skip();
    }
    let Some(focused) = env.focused_bundle.as_deref() else {
        return AutoJudgePlan::skip();
    };
    let presence = engine.presence();
    let batch = closed.into_iter().rev().find(|batch| {
        screenshot_matches_batch(focused, &batch.bundle_id)
            && should_judge_batch(
                interrupt,
                batch,
                presence,
                engine.cooldown(),
                now_ms,
                engine.cfg(),
            )
    });
    AutoJudgePlan {
        capture: batch.is_some(),
        batch,
    }
}

/// Screenshot must belong to the closed batch's app.
pub fn screenshot_matches_batch(frame_bundle: &str, batch_bundle: &str) -> bool {
    frame_bundle.eq_ignore_ascii_case(batch_bundle)
}

/// Recheck immediately before capture and before sending the judge request.
pub fn may_auto_capture_or_send(paused: bool, secure_input: bool) -> bool {
    !paused && !secure_input
}

/// Automatic judging never opens Settings for a missing API key.
pub fn auto_missing_key_opens_settings() -> bool {
    false
}

/// Tracks the missing-key notice for automatic judging.
#[derive(Debug, Default)]
pub struct AutoMissingKeyNotice {
    shown_while_missing: bool,
}

impl AutoMissingKeyNotice {
    pub fn note_key_present(&mut self, present: bool) {
        if present {
            self.shown_while_missing = false;
        }
    }

    /// Show the existing missing-key notice at most once until the key appears.
    pub fn take_notice(&mut self) -> bool {
        if self.shown_while_missing {
            return false;
        }
        self.shown_while_missing = true;
        true
    }
}

/// After `judge_activity` returns, drop the result if pause, secure input, or focus changed.
pub fn may_apply_judge_result(
    paused: bool,
    secure_input: bool,
    focused_bundle: Option<&str>,
    batch_bundle: &str,
) -> bool {
    !paused
        && !secure_input
        && focused_bundle.is_some_and(|focused| screenshot_matches_batch(focused, batch_bundle))
}

/// What the live loop does with a finished automatic judge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgeApplyOutcome {
    /// Pause, secure input, or focus changed; do not speak or draw the ring.
    Dropped,
    /// The judge request failed and the result may still be applied as an error.
    Failed,
    /// The judge succeeded and the interrupt ladder stays quiet.
    Quiet,
    /// The judge succeeded and the interrupt ladder allows speak-up.
    Speak,
}

/// Apply a finished automatic judge: drop, quiet, speak, and cooldown notes.
///
/// Matches the live loop: an Ok result always notes the model call; an Err
/// result never does. Dropped and applied errors are reported so the caller
/// can start the transient backoff. Speak-up notes the stuck comment.
pub fn apply_judge_result(
    engine: &mut ActivityEngine,
    env: &AutoJudgeEnv,
    batch: &ClosedBatch,
    interrupt: InterruptLevel,
    judged: Option<&ActivityJudge>,
    now_ms: u64,
) -> JudgeApplyOutcome {
    let apply = may_apply_judge_result(
        env.paused,
        env.secure_input,
        env.focused_bundle.as_deref(),
        &batch.bundle_id,
    );
    match judged {
        Some(judged) => {
            engine.note_model_call(now_ms);
            if !apply {
                return JudgeApplyOutcome::Dropped;
            }
            let speak =
                interrupt.allows_judged_speak(judged.stuck, judged.likely_mistake, judged.speak)
                    && ladder_allows_speak(interrupt, judged);
            if speak {
                engine.note_stuck_comment(now_ms, batch);
                JudgeApplyOutcome::Speak
            } else {
                JudgeApplyOutcome::Quiet
            }
        }
        None => {
            if apply {
                JudgeApplyOutcome::Failed
            } else {
                JudgeApplyOutcome::Dropped
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::ActivityConfig;
    use crate::activity::event::{ActivityEvent, HidSample};
    use crate::prefs::InterruptLevel;

    const ZED: &str = "dev.zed.Zed";
    const CURSOR: &str = "com.anysphere.cursor";

    fn fresh_engine() -> ActivityEngine {
        ActivityEngine::new(ActivityConfig::default())
    }

    fn focus(engine: &mut ActivityEngine, t: u64, bundle: &str) {
        focus_title(engine, t, bundle, "main.rs");
    }

    fn focus_title(engine: &mut ActivityEngine, t: u64, bundle: &str, title: &str) {
        engine
            .ingest(
                t,
                ActivityEvent::Focus {
                    bundle_id: bundle.into(),
                    title: Some(title.into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn thrash(engine: &mut ActivityEngine, start: u64) {
        for (i, sample) in [
            HidSample::key(),
            HidSample::delete(),
            HidSample::key(),
            HidSample::delete(),
            HidSample::undo(),
            HidSample::key(),
            HidSample::delete(),
            HidSample::undo(),
            HidSample::delete(),
            HidSample::undo(),
            HidSample::delete(),
            HidSample::undo(),
        ]
        .into_iter()
        .enumerate()
        {
            engine
                .ingest(start + i as u64 * 10, ActivityEvent::Hid(sample), None)
                .unwrap_or_else(|e| panic!("{e}"));
        }
    }

    fn stall_tick(engine: &mut ActivityEngine, t: u64) {
        engine
            .ingest(t, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn env(focused: &str) -> AutoJudgeEnv {
        AutoJudgeEnv {
            paused: false,
            secure_input: false,
            blocked: false,
            focused_bundle: Some(focused.into()),
        }
    }

    fn close_thrash_batch(engine: &mut ActivityEngine, bundle: &str, t0: u64) -> u64 {
        focus(engine, t0, bundle);
        thrash(engine, t0 + 30);
        let stall_at = t0 + 21_000;
        stall_tick(engine, stall_at);
        stall_at
    }

    #[test]
    fn a_to_b_switch_does_not_judge_or_capture() {
        let mut engine = fresh_engine();
        let stall_at = close_thrash_batch(&mut engine, ZED, 0);
        focus(&mut engine, stall_at + 1, CURSOR);
        let plan = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            stall_at + 1,
            &env(CURSOR),
        );
        assert!(
            plan.batch.is_none(),
            "A→B must drop A's closed batch instead of judging it under B"
        );
        assert!(!plan.capture, "A→B must not screenshot B for A's timeline");
        if let Some(batch) = plan.batch.as_ref() {
            assert!(
                screenshot_matches_batch(CURSOR, &batch.bundle_id),
                "judge may only use a screenshot of the batch's app"
            );
        }
    }

    #[test]
    fn blocked_backoff_discards_pending_and_prefers_newest() {
        let mut engine = fresh_engine();
        focus_title(&mut engine, 0, ZED, "stale.rs");
        thrash(&mut engine, 30);
        stall_tick(&mut engine, 21_000);
        let blocked = AutoJudgeEnv {
            blocked: true,
            ..env(ZED)
        };
        let skipped = plan_auto_judge(&mut engine, InterruptLevel::AlsoWhenStuck, 21_000, &blocked);
        assert!(skipped.batch.is_none());
        assert!(!skipped.capture);

        focus_title(&mut engine, 21_050, ZED, "fresh.rs");
        thrash(&mut engine, 21_080);
        stall_tick(&mut engine, 42_100);

        let plan = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            42_100,
            &env(ZED),
        );
        let batch = plan
            .batch
            .unwrap_or_else(|| panic!("newest eligible batch after backoff"));
        assert!(
            batch.timeline.contains("title=fresh.rs"),
            "must prefer newest eligible, got {}",
            batch.timeline
        );
        assert!(
            !batch.timeline.contains("title=stale.rs"),
            "stale batch must not pair with the current screenshot: {}",
            batch.timeline
        );
        assert!(plan.capture);
        assert!(
            engine.drain_closed().is_empty(),
            "older pending batches must not remain after a newest-eligible pick"
        );

        let mut pending = fresh_engine();
        focus_title(&mut pending, 0, ZED, "older.rs");
        thrash(&mut pending, 30);
        stall_tick(&mut pending, 21_000);
        focus_title(&mut pending, 21_050, ZED, "newer.rs");
        thrash(&mut pending, 21_080);
        stall_tick(&mut pending, 42_100);
        let plan = plan_auto_judge(
            &mut pending,
            InterruptLevel::AlsoWhenStuck,
            42_100,
            &env(ZED),
        );
        let batch = plan
            .batch
            .unwrap_or_else(|| panic!("newest eligible among pending"));
        assert!(
            batch.timeline.contains("title=newer.rs"),
            "must prefer newest eligible, got {}",
            batch.timeline
        );
    }

    #[test]
    fn blocked_backoff_does_not_keep_stale_pending() {
        let mut engine = fresh_engine();
        let stall_at = close_thrash_batch(&mut engine, ZED, 0);
        let blocked = AutoJudgeEnv {
            blocked: true,
            ..env(ZED)
        };
        let _ = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            stall_at,
            &blocked,
        );
        let after = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            stall_at + 1,
            &env(ZED),
        );
        assert!(
            after.batch.is_none(),
            "pending batches must be discarded while blocked, not judged later"
        );
        assert!(!after.capture);
    }

    #[test]
    fn secure_input_blocks_auto_capture_and_judge() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, ZED);
        thrash(&mut engine, 30);
        engine.set_secure_input(true);
        stall_tick(&mut engine, 21_000);
        assert!(
            !engine.closed_batches().is_empty(),
            "Tick can still close a batch while secure input is on"
        );
        let plan = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            21_000,
            &AutoJudgeEnv {
                paused: false,
                secure_input: true,
                blocked: false,
                focused_bundle: Some(ZED.into()),
            },
        );
        assert!(
            plan.batch.is_none(),
            "no automatic judge while secure input is on"
        );
        assert!(
            !plan.capture,
            "no automatic capture while secure input is on"
        );
        assert!(!may_auto_capture_or_send(false, true));
        assert!(!may_auto_capture_or_send(true, false));
        assert!(may_auto_capture_or_send(false, false));
    }

    #[test]
    fn secure_input_discards_pending_so_later_plan_does_not_judge() {
        let mut engine = fresh_engine();
        let stall_at = close_thrash_batch(&mut engine, ZED, 0);
        let skipped = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            stall_at,
            &AutoJudgeEnv {
                paused: false,
                secure_input: true,
                blocked: false,
                focused_bundle: Some(ZED.into()),
            },
        );
        assert!(skipped.batch.is_none());
        assert!(!skipped.capture);

        let after = plan_auto_judge(
            &mut engine,
            InterruptLevel::AlsoWhenStuck,
            stall_at + 1,
            &env(ZED),
        );
        assert!(
            after.batch.is_none(),
            "pending batches must be discarded while secure input is on, not judged later"
        );
        assert!(
            !after.capture,
            "secure-input skip must not capture a later screenshot for the stale batch"
        );
    }

    #[test]
    fn automatic_missing_key_does_not_open_settings_and_notices_once() {
        assert!(
            !auto_missing_key_opens_settings(),
            "automatic judging must not open Settings"
        );
        let mut notice = AutoMissingKeyNotice::default();
        notice.note_key_present(false);
        assert!(
            notice.take_notice(),
            "first missing-key batch shows the existing notice"
        );
        assert!(
            !notice.take_notice(),
            "later batches stay quiet until key state changes"
        );
        notice.note_key_present(true);
        notice.note_key_present(false);
        assert!(
            notice.take_notice(),
            "notice may show again after the key state changes"
        );
    }

    #[test]
    fn judge_result_dropped_when_paused_or_focus_changed() {
        assert!(
            !may_apply_judge_result(true, false, Some(ZED), ZED),
            "paused after judge must drop ring/comment/Watching"
        );
        assert!(
            !may_apply_judge_result(false, false, Some(CURSOR), ZED),
            "focus change after judge must drop ring/comment/Watching"
        );
        assert!(
            !may_apply_judge_result(false, true, Some(ZED), ZED),
            "secure input after judge must drop ring/comment/Watching"
        );
        assert!(may_apply_judge_result(false, false, Some(ZED), ZED));
        assert!(!screenshot_matches_batch(CURSOR, ZED));
        assert!(screenshot_matches_batch(ZED, ZED));
    }

    #[test]
    fn apply_judge_result_drops_ok_and_err_when_secure_input_turns_on() {
        let mut engine = fresh_engine();
        let stall_at = close_thrash_batch(&mut engine, ZED, 0);
        let batch = engine
            .closed_batches()
            .last()
            .cloned()
            .unwrap_or_else(|| panic!("thrash must close a batch"));
        let judged = crate::activity::judge::parse_recorded(crate::activity::THRASHING_JUDGE)
            .unwrap_or_else(|e| panic!("{e}"));
        let secure = AutoJudgeEnv {
            paused: false,
            secure_input: true,
            blocked: false,
            focused_bundle: Some(ZED.into()),
        };
        assert_eq!(
            apply_judge_result(
                &mut engine,
                &secure,
                &batch,
                InterruptLevel::AlsoWhenStuck,
                Some(&judged),
                stall_at,
            ),
            JudgeApplyOutcome::Dropped
        );
        assert_eq!(
            apply_judge_result(
                &mut engine,
                &secure,
                &batch,
                InterruptLevel::AlsoWhenStuck,
                None,
                stall_at,
            ),
            JudgeApplyOutcome::Dropped
        );
        assert_eq!(
            apply_judge_result(
                &mut engine,
                &env(ZED),
                &batch,
                InterruptLevel::AlsoWhenStuck,
                Some(&judged),
                stall_at,
            ),
            JudgeApplyOutcome::Speak
        );
    }
}
