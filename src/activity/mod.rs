//! Event-driven semantic activity tracking.
//!
//! Wake on HID / NSWorkspace focus / non-activating AX. Privacy-filter, track
//! presence vs AFK, fold mechanical batches, and keep a bounded SQLite buffer.
//! Closed batches are judged by the sidecar; speak-up follows the interrupt ladder.

mod auto_judge;
mod batch;
pub(crate) mod buffer;
mod config;
mod cooldown;
mod engine;
pub(crate) mod event;
pub(crate) mod judge;
mod presence;
mod privacy;
#[cfg(test)]
mod pbt;
#[cfg(test)]
pub(crate) mod replay;
mod speak;
pub(crate) mod wake;

#[cfg(target_os = "macos")]
pub(crate) mod macos;

pub use auto_judge::{
    AutoJudgeEnv, AutoMissingKeyNotice, JudgeApplyOutcome, apply_judge_result,
    auto_missing_key_opens_settings, may_auto_capture_or_send, plan_auto_judge,
    screenshot_matches_batch,
};
pub use config::ActivityConfig;
pub use engine::ActivityEngine;
pub use event::ActivityEvent;
pub use judge::ActivityJudge;
pub use presence::Presence;
pub use speak::speak_situation_for_tag;
pub use wake::{drain_live, notify_control, wait as wait_wake};

#[cfg(test)]
pub use batch::{BatchKind, CloseReason, ClosedBatch};
#[cfg(test)]
pub use buffer::{count_conn, load_conn};
#[cfg(test)]
pub use cooldown::CooldownGate;
#[cfg(test)]
pub use event::{HidSample, Wake};
#[cfg(test)]
pub use judge::{
    AFK_JUDGE, READING_JUDGE, STEADY_CODING_JUDGE, STEADY_CODING_MISTAKE_JUDGE, STUCK_ERROR_JUDGE,
    THRASHING_JUDGE,
};
#[cfg(test)]
pub use privacy::summary_has_typed_chars;
#[cfg(test)]
pub use replay::{
    AFK, READING, STEADY_CODING, STUCK_ERROR, THRASHING, presence_label, run_eval, run_fixture,
};

/// Install live HID-adjacent observers. No-op in `cfg(test)` unit tests.
/// `SHERPA_TEST_MODE` does not skip this path.
pub fn install_live() {
    #[cfg(target_os = "macos")]
    macos::install_live();
}

/// True after the live AX + focus observer threads have been started.
pub fn live_installed() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::live_installed()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Pid currently attached to the live AXObserver, if any.
pub fn watched_editor_pid() -> i32 {
    #[cfg(target_os = "macos")]
    {
        macos::watched_pid()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

/// True when the live AXObserver is attached to the watched editor.
pub fn observer_attached() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::observer_attached()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Retry AXObserver attach after Accessibility is granted.
pub fn request_ax_retry() {
    #[cfg(target_os = "macos")]
    {
        macos::request_ax_retry();
    }
}

/// Returns true when the watched editor pid changed and the loop was notified.
pub fn watch_editor_pid(pid: i32) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::watch_pid(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        false
    }
}

pub fn set_input_paused(paused: bool) {
    wake::set_input_paused(paused);
}

pub fn input_paused() -> bool {
    wake::input_paused()
}

pub fn discard_queued_live() {
    wake::discard_queued_live();
}

/// Apply focused-app privacy first, then drain queued HID/AX so a switch away
/// cannot attribute later input to the previous allowlisted app.
pub fn ingest_focus_then_queued_live(
    engine: &mut ActivityEngine,
    now_ms: u64,
    focus: ActivityEvent,
) {
    ingest_live(engine, now_ms, focus);
    for event in drain_live() {
        ingest_live(engine, now_ms, event);
    }
}

pub fn secure_input_enabled() -> bool {
    #[cfg(target_os = "macos")]
    {
        if cfg!(test) {
            return false;
        }
        macos::secure_input_enabled()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Live loop helper: persist through the process SQLite store.
pub fn ingest_live(engine: &mut ActivityEngine, now_ms: u64, event: ActivityEvent) {
    let result = crate::store::with_conn(|conn| engine.ingest(now_ms, event, Some(conn)));
    if let Err(err) = result {
        eprintln!("sherpa: activity ingest failed: {err}");
    }
}

pub fn recent_timeline_live(limit: usize) -> Vec<String> {
    crate::store::with_conn(|conn| buffer::recent_summaries(conn, limit)).unwrap_or_default()
}

pub fn clear_live_buffer() {
    let _ = crate::store::with_conn(buffer::clear_conn);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::InterruptLevel;
    use crate::store;
    use rusqlite::Connection;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn temp_conn(tag: &str) -> (std::path::PathBuf, Connection) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("sherpa-activity-{tag}-{nanos}.db"));
        let conn = store::open_at(&path, None).unwrap_or_else(|e| panic!("open: {e}"));
        buffer::ensure_schema(&conn).unwrap_or_else(|e| panic!("schema: {e}"));
        (path, conn)
    }

    fn assert_fixture(raw: &str) {
        let (_path, conn) = temp_conn("fix");
        let fixture = replay::parse_fixture(raw).unwrap_or_else(|e| panic!("parse: {e}"));
        let result = run_fixture(raw, &conn).unwrap_or_else(|e| panic!("run: {e}"));
        assert_eq!(result.name, fixture.name);
        assert_eq!(
            presence_label(result.presence),
            fixture.expect.presence,
            "{} presence",
            fixture.name
        );
        assert_eq!(
            result.candidate, fixture.expect.candidate,
            "{} candidate",
            fixture.name
        );
        assert_eq!(result.quiet, fixture.expect.quiet, "{} quiet", fixture.name);
        if let Some(min) = fixture.expect.closed_min {
            assert!(
                result.closed >= min,
                "{} closed {} < {min}",
                fixture.name,
                result.closed
            );
        }
        for summary in &result.summaries {
            assert!(
                !summary_has_typed_chars(summary),
                "{} stored typed chars: {summary}",
                fixture.name
            );
        }
    }

    fn eval_trace(raw: &str, recorded: &str, interrupt: InterruptLevel) -> replay::EvalResult {
        let (_path, conn) = temp_conn("eval");
        run_eval(raw, recorded, interrupt, &conn).unwrap_or_else(|e| panic!("eval: {e}"))
    }

    #[test]
    fn replay_steady_coding_quiet() {
        assert_fixture(STEADY_CODING);
    }

    #[test]
    fn replay_reading_quiet() {
        assert_fixture(READING);
    }

    #[test]
    fn replay_thrashing_candidate() {
        assert_fixture(THRASHING);
    }

    #[test]
    fn replay_stuck_error_presence_candidate() {
        assert_fixture(STUCK_ERROR);
    }

    #[test]
    fn replay_afk_quiet() {
        assert_fixture(AFK);
    }

    #[test]
    fn eval_steady_coding_quiet_recorded() {
        let result = eval_trace(STEADY_CODING, STEADY_CODING_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert_eq!(result.model_calls, 0);
        assert_eq!(result.screenshots, 0);
        assert_eq!(result.speaks, 0);
    }

    #[test]
    fn eval_steady_typing_mistake_under_when_i_make_a_mistake() {
        let stuck_ladder = eval_trace(
            STEADY_CODING,
            STEADY_CODING_MISTAKE_JUDGE,
            InterruptLevel::AlsoWhenStuck,
        );
        assert_eq!(stuck_ladder.model_calls, 0);
        assert_eq!(stuck_ladder.screenshots, 0);
        assert_eq!(stuck_ladder.speaks, 0);

        let mistake = eval_trace(
            STEADY_CODING,
            STEADY_CODING_MISTAKE_JUDGE,
            InterruptLevel::AlsoWhenIErr,
        );
        assert!(
            mistake.model_calls >= 1,
            "steady typing with a likely mistake must reach the judge"
        );
        assert_eq!(mistake.screenshots, mistake.model_calls);
        assert!(mistake.speaks >= 1);
        let judge = mistake
            .last_judge
            .unwrap_or_else(|| panic!("recorded judge"));
        assert_eq!(judge.activity, "writing_code");
        assert!(judge.likely_mistake);
        assert!(!judge.stuck);

        let reading = eval_trace(READING, READING_JUDGE, InterruptLevel::AlsoWhenIErr);
        assert_eq!(reading.model_calls, 0);
        assert_eq!(reading.screenshots, 0);
        assert_eq!(reading.speaks, 0);
    }

    #[test]
    fn eval_reading_quiet_recorded() {
        let result = eval_trace(READING, READING_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert_eq!(result.model_calls, 0);
        assert_eq!(result.screenshots, 0);
        assert_eq!(result.speaks, 0);
    }

    #[test]
    fn eval_thrashing_recorded_speaks_when_stuck() {
        let asked = eval_trace(THRASHING, THRASHING_JUDGE, InterruptLevel::OnlyWhenAsked);
        assert_eq!(asked.model_calls, 0);
        assert_eq!(asked.screenshots, 0);
        assert_eq!(asked.speaks, 0);

        let stuck = eval_trace(THRASHING, THRASHING_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert!(stuck.model_calls >= 1, "thrashing must be judged");
        assert_eq!(stuck.screenshots, stuck.model_calls);
        assert!(stuck.speaks >= 1);
        let judge = stuck
            .last_judge
            .unwrap_or_else(|| panic!("recorded judge"));
        assert_eq!(judge.activity, "thrashing");
        assert!(judge.stuck);
    }

    #[test]
    fn eval_thrash_then_switch_allowlisted_editor_is_quiet() {
        let raw = r#"{
            "name": "thrash-then-switch",
            "stall_secs": 20,
            "afk_secs": 75,
            "events": [
                {"t_ms": 0, "type": "focus", "bundle_id": "dev.zed.Zed", "title": "main.rs", "allowlisted": true, "pid": 11},
                {"t_ms": 30, "type": "hid", "hid": "key"},
                {"t_ms": 80, "type": "hid", "hid": "del"},
                {"t_ms": 120, "type": "hid", "hid": "key"},
                {"t_ms": 160, "type": "hid", "hid": "del"},
                {"t_ms": 200, "type": "hid", "hid": "undo"},
                {"t_ms": 250, "type": "hid", "hid": "key"},
                {"t_ms": 290, "type": "hid", "hid": "del"},
                {"t_ms": 330, "type": "hid", "hid": "undo"},
                {"t_ms": 380, "type": "hid", "hid": "del"},
                {"t_ms": 420, "type": "hid", "hid": "undo"},
                {"t_ms": 470, "type": "hid", "hid": "del"},
                {"t_ms": 520, "type": "hid", "hid": "undo"},
                {"t_ms": 530, "type": "focus", "bundle_id": "com.anysphere.cursor", "title": "main.rs", "allowlisted": true, "pid": 12}
            ],
            "expect": {"quiet": false, "candidate": true, "presence": "stall", "closed_min": 1}
        }"#;
        let switched = eval_trace(raw, THRASHING_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert_eq!(
            switched.screenshots, 0,
            "A→B must not screenshot B for A's batch"
        );
        assert_eq!(switched.model_calls, 0);
        assert_eq!(switched.speaks, 0);

        let same_app = eval_trace(THRASHING, THRASHING_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert!(
            same_app.model_calls >= 1,
            "same-app thrash batches must still be judged"
        );
        assert_eq!(same_app.screenshots, same_app.model_calls);
        assert!(same_app.speaks >= 1);
    }

    #[test]
    fn eval_stuck_error_recorded_respects_mistake_ladder() {
        let stuck = eval_trace(STUCK_ERROR, STUCK_ERROR_JUDGE, InterruptLevel::AlsoWhenStuck);
        assert!(stuck.model_calls >= 1);
        assert_eq!(stuck.screenshots, stuck.model_calls);
        assert!(stuck.speaks >= 1);
        let judge = stuck
            .last_judge
            .unwrap_or_else(|| panic!("recorded judge"));
        assert_eq!(judge.activity, "debugging");
        assert!(judge.stuck);
        assert!(judge.likely_mistake);

        let mistake = eval_trace(STUCK_ERROR, STUCK_ERROR_JUDGE, InterruptLevel::AlsoWhenIErr);
        assert!(mistake.speaks >= 1);
    }

    #[test]
    fn eval_afk_quiet_recorded() {
        let result = eval_trace(AFK, AFK_JUDGE, InterruptLevel::AlsoWhenIErr);
        assert_eq!(result.model_calls, 0);
        assert_eq!(result.screenshots, 0);
        assert_eq!(result.speaks, 0);
        assert_eq!(presence_label(result.presence), "afk");
    }

    #[test]
    fn recorded_judge_parser_matches_sidecar_thresholds() {
        let quiet = judge::parse_recorded(STEADY_CODING_JUDGE).unwrap_or_else(|e| panic!("{e}"));
        assert!(!quiet.speak);
        let thrash = judge::parse_recorded(THRASHING_JUDGE).unwrap_or_else(|e| panic!("{e}"));
        assert!(thrash.speak && thrash.stuck);
    }

    #[test]
    fn wake_on_event_idle_does_not_busy_poll() {
        let (tx, rx) = std::sync::mpsc::channel();
        let start = std::time::Instant::now();
        let wake = wake::wait_on(&rx, Duration::from_millis(40));
        assert_eq!(wake, Wake::Deadline);
        assert!(start.elapsed() >= Duration::from_millis(30));
        tx.send(Wake::Hid).unwrap_or_else(|e| panic!("send: {e}"));
        assert_eq!(wake::wait_on(&rx, Duration::from_secs(1)), Wake::Hid);
    }

    #[test]
    fn presence_vs_afk_cutoffs() {
        let cfg = ActivityConfig::default().clamped();
        let mut engine = ActivityEngine::new(cfg.clone());
        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(10, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(
                10 + cfg.stall.as_millis() as u64 - 1,
                ActivityEvent::Tick,
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.presence(), Presence::Present);
        engine
            .ingest(10 + cfg.stall.as_millis() as u64, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.presence(), Presence::Stall);
        engine
            .ingest(10 + cfg.afk.as_millis() as u64, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.presence(), Presence::Afk);
    }

    #[test]
    fn batch_closes_on_pause_focus_and_max() {
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        let focus = |bundle: &str| ActivityEvent::Focus {
            bundle_id: bundle.into(),
            title: Some("a.rs".into()),
            pid: Some(1),
            allowlisted: true,
        };
        engine
            .ingest(0, focus("dev.zed.Zed"), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(2, focus("com.microsoft.VSCode"), None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            engine.closed_batches().last().map(|b| b.reason),
            Some(CloseReason::Focus)
        );

        engine
            .ingest(3, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(4, ActivityEvent::Pause(true), None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            engine.closed_batches().last().map(|b| b.reason),
            Some(CloseReason::Pause)
        );

        engine
            .ingest(5, ActivityEvent::Pause(false), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(6, focus("dev.zed.Zed"), None)
            .unwrap_or_else(|e| panic!("{e}"));
        for i in 0..ActivityConfig::default().batch_max_events {
            engine
                .ingest(10 + i as u64, ActivityEvent::Hid(HidSample::key()), None)
                .unwrap_or_else(|e| panic!("{e}"));
        }
        assert_eq!(
            engine.closed_batches().last().map(|b| b.reason),
            Some(CloseReason::Max)
        );
    }

    #[test]
    fn cooldown_and_dedupe_hooks() {
        let cfg = ActivityConfig::default();
        let mut gate = CooldownGate::default();
        let batch = ClosedBatch {
            timeline: "app=dev.zed.Zed del×8 close=Stall".into(),
            bundle_id: "dev.zed.Zed".into(),
            reason: CloseReason::Stall,
            kind: BatchKind::Thrash,
            candidate: true,
            stuck_key: "dev.zed.Zed|main.rs|Thrash".into(),
        };
        assert!(gate.allow_candidate(0, &cfg, &batch, Presence::Stall));
        gate.note_stuck_comment(0, &batch);
        assert!(!gate.may_call_model(1_000, &cfg));
        assert!(!gate.allow_candidate(1_000, &cfg, &batch, Presence::Stall));
        assert!(gate.may_call_model(cfg.model_gap.as_millis() as u64, &cfg));
        assert!(!gate.may_stuck_comment(cfg.model_gap.as_millis() as u64, &cfg));
        assert!(!gate.dedupe_allows(&batch));
        let changed = ClosedBatch {
            timeline: "app=dev.zed.Zed del×9 close=Stall".into(),
            ..batch.clone()
        };
        assert!(gate.dedupe_allows(&changed));
        assert!(CooldownGate::quiet_presence(
            BatchKind::SteadyTyping,
            Presence::Present
        ));
        assert!(CooldownGate::quiet_presence(
            BatchKind::Reading,
            Presence::Stall
        ));
        assert!(CooldownGate::quiet_presence(
            BatchKind::Error,
            Presence::Afk
        ));
    }

    #[test]
    fn sqlite_retention_and_pause_clear() {
        let (_path, conn) = temp_conn("buf");
        let cfg = ActivityConfig {
            buffer_max_rows: 5,
            buffer_max_age: Duration::from_secs(2),
            ..ActivityConfig::default()
        };
        let mut engine = ActivityEngine::new(cfg);
        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        for i in 0..12 {
            engine
                .ingest(10 + i, ActivityEvent::Hid(HidSample::key()), Some(&conn))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let n = count_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        assert!(n <= 5, "row cap, got {n}");
        engine
            .ingest(5_000, ActivityEvent::Tick, Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        let rows = load_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            rows.iter().all(|r| r.at_ms >= 3_000),
            "age trim should drop rows older than 2s: {rows:?}"
        );
        engine
            .ingest(5_001, ActivityEvent::Pause(true), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(count_conn(&conn).unwrap_or_else(|e| panic!("{e}")), 0);
    }

    #[test]
    fn privacy_drops_pause_allowlist_and_secure_input() {
        let (_path, conn) = temp_conn("priv");
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "com.apple.Safari".into(),
                    title: Some("news".into()),
                    pid: Some(9),
                    allowlisted: false,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(count_conn(&conn).unwrap_or_else(|e| panic!("{e}")), 0);

        engine
            .ingest(
                2,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        engine.set_secure_input(true);
        engine
            .ingest(3, ActivityEvent::Hid(HidSample::key()), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        let after_secure = count_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        engine.set_secure_input(false);
        engine
            .ingest(4, ActivityEvent::Pause(true), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(5, ActivityEvent::Hid(HidSample::key()), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(count_conn(&conn).unwrap_or_else(|e| panic!("{e}")), 0);
        assert!(
            after_secure >= 1,
            "allowlisted focus should persist before secure drop"
        );
        let rows = load_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        assert!(rows.iter().all(|r| !summary_has_typed_chars(&r.summary)));
    }

    #[test]
    fn live_observers_skip_under_test() {
        // cfg!(test) still skips live taps so unit tests stay in-process.
        // SHERPA_TEST_MODE must not be the skip switch for the live binary.
        install_live();
        crate::hid_tap::install();
        assert!(!live_installed());
        assert!(!crate::hid_tap::tap_active());
    }

    struct LiveInputGuard;

    impl Drop for LiveInputGuard {
        fn drop(&mut self) {
            set_input_paused(false);
            discard_queued_live();
            #[cfg(target_os = "macos")]
            macos::reset_watched_pid();
        }
    }

    #[test]
    fn watch_pid_does_not_self_wake_when_unchanged() {
        let _guard = LiveInputGuard;
        #[cfg(target_os = "macos")]
        {
            macos::reset_watched_pid();
            let _ = drain_live();
            assert!(
                watch_editor_pid(4242),
                "first watch of a pid should notify the AX observer"
            );
            assert_eq!(macos::watched_pid(), 4242);
            assert!(
                !watch_editor_pid(4242),
                "unchanged watched pid must not notify Wake::Ax"
            );
            assert!(
                watch_editor_pid(4243),
                "a new watched pid should notify once"
            );
            assert!(!watch_editor_pid(4243));
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert!(!watch_editor_pid(4242));
            assert!(!watch_editor_pid(4242));
        }
    }

    #[test]
    fn paused_input_is_dropped_and_not_stored_on_unpause() {
        let _guard = LiveInputGuard;
        let (_path, conn) = temp_conn("pause-hid");
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        set_input_paused(false);
        discard_queued_live();

        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        let before_pause = count_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            before_pause >= 1,
            "pre-pause allowlisted HID should persist"
        );

        set_input_paused(true);
        discard_queued_live();
        engine
            .ingest(2, ActivityEvent::Pause(true), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(count_conn(&conn).unwrap_or_else(|e| panic!("{e}")), 0);

        wake::push_hid(HidSample::key());
        wake::push_hid(HidSample::delete());
        assert!(
            drain_live().is_empty(),
            "HID while paused must not enter the live queue"
        );
        // Leftover queue from a tap that raced the pause flag must still be discarded.
        wake::push_live(ActivityEvent::Hid(HidSample::key()), Wake::Hid);
        discard_queued_live();
        assert!(
            drain_live().is_empty(),
            "pause window must not leave queued live input"
        );

        engine
            .ingest(3, ActivityEvent::Pause(false), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));
        set_input_paused(false);
        engine
            .ingest(
                4,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        for event in drain_live() {
            engine
                .ingest(5, event, Some(&conn))
                .unwrap_or_else(|e| panic!("{e}"));
        }
        let rows = load_conn(&conn).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            rows.iter().all(|r| r.kind != "hid"),
            "pause-window HID must not be stored after unpause: {rows:?}"
        );
    }

    #[test]
    fn queued_hid_after_leave_allowlist_is_not_attributed_to_prior_app() {
        let _guard = LiveInputGuard;
        let (_path, conn) = temp_conn("focus-drain");
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        set_input_paused(false);
        discard_queued_live();

        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), Some(&conn))
            .unwrap_or_else(|e| panic!("{e}"));

        wake::push_hid(HidSample::key());
        wake::push_hid(HidSample::key());
        wake::push_hid(HidSample::key());

        engine
            .ingest(
                2,
                ActivityEvent::Focus {
                    bundle_id: "com.apple.Safari".into(),
                    title: Some("news".into()),
                    pid: Some(9),
                    allowlisted: false,
                },
                Some(&conn),
            )
            .unwrap_or_else(|e| panic!("{e}"));
        for event in drain_live() {
            engine
                .ingest(3, event, Some(&conn))
                .unwrap_or_else(|e| panic!("{e}"));
        }

        let closed = engine.closed_batches();
        let last = closed
            .last()
            .unwrap_or_else(|| panic!("leaving the allowlist should close the open batch"));
        assert!(
            last.timeline.contains("key×1"),
            "pre-switch typing should close with the prior app: {}",
            last.timeline
        );
        assert!(
            !last.timeline.contains("key×4"),
            "HID after switch to a non-allowlisted app must not land on the prior app: {}",
            last.timeline
        );
        assert_eq!(count_conn(&conn).unwrap_or_else(|e| panic!("{e}")), 0);
    }
}
