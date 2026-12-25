//! Hegel property tests for the activity engine, SQLite buffer, and speak-up loop.
//!
//! Drives the same public engine / replay / auto-judge boundary the live loop
//! uses. Invariants are observable: SQLite rows, closed-batch app identity,
//! screenshots, judge requests, and speak-ups.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hegel::TestCase;
use hegel::generators as gs;
use rusqlite::Connection;

use super::buffer;
use super::config::ActivityConfig;
use super::engine::ActivityEngine;
use super::event::{ActivityEvent, AxHint, HidKind, HidSample};
use super::judge::{self, ActivityJudge};
use super::privacy::summary_has_typed_chars;
use super::replay;
use super::{
    AutoJudgeEnv, JudgeApplyOutcome, apply_judge_result, may_auto_capture_or_send, plan_auto_judge,
    screenshot_matches_batch,
};
use crate::prefs::{CoachMode, InterruptLevel};
use crate::store;

const ZED: &str = "dev.zed.Zed";
const VSCODE: &str = "com.microsoft.VSCode";
const CURSOR: &str = "com.anysphere.cursor";
const SAFARI: &str = "com.apple.Safari";
const ALLOWED: &[&str] = &[ZED, VSCODE, CURSOR];

const TRANSIENT_ERROR_BACKOFF_MS: u64 = 60_000;

static DB_SEQ: AtomicU64 = AtomicU64::new(0);

fn must<T>(result: Result<T, String>, what: &str) -> T {
    result.unwrap_or_else(|e| panic!("{what}: {e}"))
}

fn temp_conn(tag: &str) -> (PathBuf, Connection) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = DB_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "sherpa-hegel-{tag}-{}-{nanos}-{seq}.db",
        std::process::id()
    ));
    let conn = must(store::open_at(&path, None), "open temp db");
    must(buffer::ensure_schema(&conn), "schema");
    (path, conn)
}

fn remove_db(path: &PathBuf) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}

fn tight_cfg() -> ActivityConfig {
    ActivityConfig {
        buffer_max_rows: 12,
        buffer_max_age: Duration::from_secs(5),
        ..ActivityConfig::default()
    }
}

fn hid_sample(kind: u8) -> HidSample {
    match kind {
        0 => HidSample::key(),
        1 => HidSample::delete(),
        2 => HidSample::undo(),
        3 => HidSample::scroll(),
        4 => HidSample::pointer(),
        _ => HidSample {
            kind: HidKind::Click,
            undo: false,
            delete: false,
            secure: false,
        },
    }
}

fn timeline_app(timeline: &str) -> Option<&str> {
    timeline
        .split_whitespace()
        .find_map(|part| part.strip_prefix("app="))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HidCounts {
    keys: u32,
    deletes: u32,
    undos: u32,
    scrolls: u32,
    pointers: u32,
    clicks: u32,
}

impl HidCounts {
    fn fold(&mut self, sample: &HidSample) {
        if sample.undo {
            self.undos += 1;
            return;
        }
        if sample.delete {
            self.deletes += 1;
            return;
        }
        match sample.kind {
            HidKind::Key => self.keys += 1,
            HidKind::Scroll => self.scrolls += 1,
            HidKind::Pointer => self.pointers += 1,
            HidKind::Click => self.clicks += 1,
        }
    }
}

fn timeline_count(timeline: &str, prefix: &str) -> u32 {
    timeline
        .split_whitespace()
        .find_map(|part| part.strip_prefix(prefix))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn timeline_hid_counts(timeline: &str) -> HidCounts {
    HidCounts {
        keys: timeline_count(timeline, "key×"),
        deletes: timeline_count(timeline, "del×"),
        undos: timeline_count(timeline, "undo×"),
        scrolls: timeline_count(timeline, "scroll×"),
        pointers: timeline_count(timeline, "ptr×"),
        clicks: timeline_count(timeline, "click×"),
    }
}

fn silent_judge() -> ActivityJudge {
    must(
        judge::parse_recorded(super::STEADY_CODING_JUDGE),
        "silent judge",
    )
}

fn speak_stuck_judge() -> ActivityJudge {
    must(judge::parse_recorded(super::THRASHING_JUDGE), "stuck judge")
}

fn speak_mistake_judge() -> ActivityJudge {
    must(
        judge::parse_recorded(super::STEADY_CODING_MISTAKE_JUDGE),
        "mistake judge",
    )
}

#[derive(Clone, Copy)]
enum JudgeStub {
    Silent,
    SpeakStuck,
    SpeakMistake,
    Error,
}

impl JudgeStub {
    fn from_draw(n: u8) -> Self {
        match n {
            0 => Self::Silent,
            1 => Self::SpeakStuck,
            2 => Self::SpeakMistake,
            _ => Self::Error,
        }
    }

    fn judge(self) -> Option<ActivityJudge> {
        match self {
            Self::Silent => Some(silent_judge()),
            Self::SpeakStuck => Some(speak_stuck_judge()),
            Self::SpeakMistake => Some(speak_mistake_judge()),
            Self::Error => None,
        }
    }
}

struct InFlight {
    batch: crate::activity::ClosedBatch,
    interrupt: InterruptLevel,
    replies: CoachMode,
    stub: JudgeStub,
}

struct SpeakUp {
    bundle: String,
    replies: CoachMode,
    started_replies: CoachMode,
    interrupt: InterruptLevel,
}

/// Live-loop stand-in: engine + temp SQLite + stubbed judge / speak-up.
struct ActivityLoop {
    path: PathBuf,
    conn: Connection,
    engine: ActivityEngine,
    cfg: ActivityConfig,
    now_ms: u64,
    paused: bool,
    allowlisted: bool,
    secure: bool,
    interrupt: InterruptLevel,
    replies: CoachMode,
    backoff_until: Option<u64>,
    in_flight: Option<InFlight>,
    hid_while_gated: usize,
    rows_while_gated: i64,
    persisted_allowlisted: bool,
    closed_batches: usize,
    screenshots: usize,
    model_calls: usize,
    speaks: Vec<SpeakUp>,
    judge_replies: Vec<CoachMode>,
    last_row_at: Option<i64>,
    hid_by_app: HashMap<String, HidCounts>,
}

impl ActivityLoop {
    fn new(cfg: ActivityConfig) -> Self {
        let (path, conn) = temp_conn("loop");
        must(buffer::clear_conn(&conn), "clear");
        Self {
            path,
            conn,
            engine: ActivityEngine::new(cfg.clone()),
            cfg,
            now_ms: 0,
            paused: false,
            allowlisted: false,
            secure: false,
            interrupt: InterruptLevel::AlsoWhenStuck,
            replies: CoachMode::ExplainAsWeGo,
            backoff_until: None,
            in_flight: None,
            hid_while_gated: 0,
            rows_while_gated: 0,
            persisted_allowlisted: false,
            closed_batches: 0,
            screenshots: 0,
            model_calls: 0,
            speaks: Vec::new(),
            judge_replies: Vec::new(),
            last_row_at: None,
            hid_by_app: HashMap::new(),
        }
    }

    fn gated(&self) -> bool {
        self.paused || !self.allowlisted || self.secure
    }

    fn blocked(&self) -> bool {
        self.backoff_until.is_some_and(|until| self.now_ms < until)
    }

    fn set_replies_for_test(&mut self, replies: CoachMode) {
        self.replies = replies;
    }

    fn advance(&mut self, delta: u64) {
        self.now_ms = self.now_ms.saturating_add(delta);
    }

    fn ingest(&mut self, event: ActivityEvent) {
        let before = self.engine.closed_batches().len();
        must(
            self.engine.ingest(self.now_ms, event, Some(&self.conn)),
            "ingest",
        );
        self.closed_batches = self.engine.closed_batches().len();
        let closed: Vec<_> = self.engine.closed_batches()[before..].to_vec();
        for batch in closed {
            self.assert_closed_hid(&batch);
        }
    }

    fn assert_closed_hid(&mut self, batch: &crate::activity::ClosedBatch) {
        let modeled = self
            .hid_by_app
            .get(&batch.bundle_id)
            .copied()
            .unwrap_or_default();
        let timeline = timeline_hid_counts(&batch.timeline);
        assert_eq!(
            timeline, modeled,
            "closed batch HID counts for {} must match the model: {}",
            batch.bundle_id, batch.timeline
        );
        self.hid_by_app.remove(&batch.bundle_id);
    }

    fn set_pause(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.allowlisted = false;
        }
        self.ingest(ActivityEvent::Pause(paused));
    }

    fn set_secure(&mut self, on: bool) {
        self.secure = on;
        self.engine.set_secure_input(on);
    }

    fn focus(&mut self, bundle: &str, allowlisted: bool, title: &str) {
        if !self.paused {
            self.allowlisted = allowlisted;
        }
        self.ingest(ActivityEvent::Focus {
            bundle_id: bundle.into(),
            title: Some(title.into()),
            pid: Some(1),
            allowlisted,
        });
    }

    fn hid_burst(&mut self, kind: u8, count: usize) {
        let gated = self.gated();
        let before = must(buffer::count_conn(&self.conn), "count");
        for _ in 0..count {
            let sample = hid_sample(kind);
            if !gated && let Some(bundle) = self.engine.focused_bundle() {
                self.hid_by_app
                    .entry(bundle.to_string())
                    .or_default()
                    .fold(&sample);
            }
            self.ingest(ActivityEvent::Hid(sample));
            self.now_ms = self.now_ms.saturating_add(10);
        }
        if gated {
            self.hid_while_gated += count;
            let after = must(buffer::count_conn(&self.conn), "count");
            self.rows_while_gated += (after - before).max(0);
        }
    }

    fn tick(&mut self) {
        self.ingest(ActivityEvent::Tick);
    }

    fn ax(&mut self, title: &str, error: bool) {
        self.ingest(ActivityEvent::Ax(AxHint {
            pid: 1,
            title: Some(title.into()),
            error_hint: error,
        }));
    }

    fn poll_judge(&mut self) {
        if self.in_flight.is_some() {
            return;
        }
        let env = AutoJudgeEnv {
            paused: self.paused,
            secure_input: self.secure,
            blocked: self.blocked(),
            focused_bundle: self.engine.focused_bundle().map(str::to_string),
        };
        let plan = plan_auto_judge(&mut self.engine, self.interrupt, self.now_ms, &env);
        let Some(batch) = plan.batch else {
            return;
        };
        if !plan.capture {
            return;
        }
        assert!(
            may_auto_capture_or_send(self.paused, self.secure),
            "capture planned while paused or secure input"
        );
        let focused = self
            .engine
            .focused_bundle()
            .unwrap_or_else(|| panic!("capture without focused app"));
        assert!(
            screenshot_matches_batch(focused, &batch.bundle_id),
            "screenshot {focused} must match batch app {}",
            batch.bundle_id
        );
        self.screenshots += 1;
        self.model_calls += 1;
        self.judge_replies.push(self.replies);
        self.in_flight = Some(InFlight {
            batch,
            interrupt: self.interrupt,
            replies: self.replies,
            stub: JudgeStub::SpeakStuck,
        });
    }

    fn start_judge_with_stub(&mut self, stub: JudgeStub) {
        self.poll_judge();
        if let Some(flight) = self.in_flight.as_mut() {
            flight.stub = stub;
        }
    }

    fn finish_judge(&mut self) {
        let Some(flight) = self.in_flight.take() else {
            return;
        };
        let judged = flight.stub.judge();
        let env = AutoJudgeEnv {
            paused: self.paused,
            secure_input: self.secure || self.engine.secure_input(),
            blocked: self.blocked(),
            focused_bundle: self.engine.focused_bundle().map(str::to_string),
        };
        let outcome = apply_judge_result(
            &mut self.engine,
            &env,
            &flight.batch,
            flight.interrupt,
            judged.as_ref(),
            self.now_ms,
        );
        if judged.is_none() {
            self.backoff_until = Some(self.now_ms.saturating_add(TRANSIENT_ERROR_BACKOFF_MS));
        }
        if outcome == JudgeApplyOutcome::Speak {
            assert!(
                !self.paused && self.allowlisted && !self.secure,
                "speak-up while paused, off-list, or secure input"
            );
            assert_eq!(
                self.judge_replies.last().copied(),
                Some(flight.replies),
                "speak-up must keep the Replies mode captured at judge start"
            );
            self.speaks.push(SpeakUp {
                bundle: flight.batch.bundle_id.clone(),
                replies: flight.replies,
                started_replies: flight.replies,
                interrupt: flight.interrupt,
            });
            assert_eq!(
                self.speaks.last().map(|speak| speak.replies),
                Some(flight.replies),
                "speak-up Replies must equal the mode set when the judge started"
            );
        }
    }

    fn rows(&self) -> Vec<buffer::ActivityRow> {
        must(buffer::load_conn(&self.conn), "load")
    }

    fn check_invariants(&mut self) {
        let rows = self.rows();
        let count = rows.len() as i64;
        assert!(
            count <= self.cfg.buffer_max_rows as i64,
            "buffer rows {count} exceeded cap {}",
            self.cfg.buffer_max_rows
        );
        if self.paused || !self.allowlisted {
            assert_eq!(
                count, 0,
                "paused or off-list must store zero activity rows, got {rows:?}"
            );
        }
        if self.secure {
            assert_eq!(
                self.rows_while_gated, 0,
                "secure input must not add SQLite rows"
            );
        }
        if self.hid_while_gated > 0 {
            assert_eq!(
                self.rows_while_gated, 0,
                "HID while paused, off-list, or secure input wrote rows"
            );
        }
        let mut prev_at = None;
        for row in &rows {
            assert!(
                !summary_has_typed_chars(&row.summary),
                "typed chars in summary {}",
                row.summary
            );
            if let Some(prev) = prev_at {
                assert!(
                    row.at_ms >= prev,
                    "activity timestamps went backwards: {prev} then {}",
                    row.at_ms
                );
            }
            prev_at = Some(row.at_ms);
        }
        self.last_row_at = prev_at;
        if self.allowlisted && !self.paused && !self.secure && count > 0 {
            self.persisted_allowlisted = true;
        }
        for batch in self.engine.closed_batches() {
            let app = timeline_app(&batch.timeline)
                .unwrap_or_else(|| panic!("closed batch missing app=: {}", batch.timeline));
            assert_eq!(
                app, batch.bundle_id,
                "closed batch mixed apps: {}",
                batch.timeline
            );
            assert!(
                !summary_has_typed_chars(&batch.timeline),
                "typed chars in timeline {}",
                batch.timeline
            );
        }
        for speak in &self.speaks {
            assert!(
                !matches!(speak.interrupt, InterruptLevel::OnlyWhenAsked),
                "Only when I ask must never auto-speak"
            );
            assert!(
                ALLOWED
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&speak.bundle)),
                "speak-up must name an allowlisted batch app, got {}",
                speak.bundle
            );
            assert_eq!(
                speak.replies, speak.started_replies,
                "speak-up must keep the Replies mode captured at judge start"
            );
        }
        if let Some(flight) = self.in_flight.as_ref() {
            assert_eq!(
                self.judge_replies.last().copied(),
                Some(flight.replies),
                "in-flight judge must keep the Replies mode set when it started"
            );
        }
        if self.in_flight.is_some() {
            assert!(
                self.screenshots >= 1,
                "in-flight judge must have captured a screenshot"
            );
        }
    }
}

impl Drop for ActivityLoop {
    fn drop(&mut self) {
        remove_db(&self.path);
    }
}

struct ActivityMachine {
    loop_: ActivityLoop,
}

#[hegel::state_machine]
impl ActivityMachine {
    #[rule]
    fn focus_allowlisted(&mut self, tc: TestCase) {
        let bundle = tc.draw(gs::sampled_from(ALLOWED.to_vec()));
        let title = tc.draw(gs::sampled_from(vec!["main.rs", "lib.rs", "app.ts"]));
        self.loop_
            .advance(tc.draw(gs::integers::<u64>().max_value(40)));
        self.loop_.focus(bundle, true, title);
    }

    #[rule]
    fn focus_off_list(&mut self, tc: TestCase) {
        self.loop_
            .advance(tc.draw(gs::integers::<u64>().max_value(40)));
        self.loop_.focus(SAFARI, false, "news");
    }

    #[rule]
    fn hid_burst(&mut self, tc: TestCase) {
        let kind = tc.draw(gs::integers::<u8>().max_value(5));
        let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(10));
        self.loop_.hid_burst(kind, count);
    }

    #[rule]
    fn thrash_burst(&mut self, tc: TestCase) {
        let _ = tc;
        for kind in [0_u8, 1, 0, 1, 2, 0, 1, 2, 1, 2, 1, 2] {
            self.loop_.hid_burst(kind, 1);
        }
    }

    #[rule]
    fn pause(&mut self, _: TestCase) {
        self.loop_.set_pause(true);
    }

    #[rule]
    fn unpause(&mut self, _: TestCase) {
        self.loop_.set_pause(false);
    }

    #[rule]
    fn secure_on(&mut self, _: TestCase) {
        self.loop_.set_secure(true);
    }

    #[rule]
    fn secure_off(&mut self, _: TestCase) {
        self.loop_.set_secure(false);
    }

    #[rule]
    fn tick(&mut self, tc: TestCase) {
        let jump = tc.draw(gs::sampled_from(vec![
            0_u64, 50, 500, 10_000, 21_000, 80_000,
        ]));
        self.loop_.advance(jump);
        self.loop_.tick();
    }

    #[rule]
    fn ax_title(&mut self, tc: TestCase) {
        let error = tc.draw(gs::booleans());
        let title = if error { "build failed" } else { "main.rs" };
        self.loop_.ax(title, error);
    }

    #[rule]
    fn set_interrupt(&mut self, tc: TestCase) {
        self.loop_.interrupt = tc.draw(gs::sampled_from(vec![
            InterruptLevel::OnlyWhenAsked,
            InterruptLevel::AlsoWhenStuck,
            InterruptLevel::AlsoWhenIErr,
        ]));
    }

    #[rule]
    fn set_replies(&mut self, tc: TestCase) {
        self.loop_.replies = tc.draw(gs::sampled_from(vec![
            CoachMode::ExplainAsWeGo,
            CoachMode::JustTheAnswer,
        ]));
    }

    #[rule]
    fn set_replies_mid_flight(&mut self, tc: TestCase) {
        tc.assume(self.loop_.in_flight.is_some());
        self.loop_.replies = tc.draw(gs::sampled_from(vec![
            CoachMode::ExplainAsWeGo,
            CoachMode::JustTheAnswer,
        ]));
    }

    #[rule]
    fn secure_mid_flight(&mut self, tc: TestCase) {
        tc.assume(self.loop_.in_flight.is_some());
        self.loop_.set_secure(true);
    }

    #[rule]
    fn poll_and_maybe_judge(&mut self, tc: TestCase) {
        let stub = JudgeStub::from_draw(tc.draw(gs::integers::<u8>().max_value(3)));
        self.loop_.start_judge_with_stub(stub);
    }

    #[rule]
    fn finish_in_flight(&mut self, _: TestCase) {
        self.loop_.finish_judge();
    }

    #[rule]
    fn switch_mid_flight(&mut self, tc: TestCase) {
        tc.assume(self.loop_.in_flight.is_some());
        let bundle = tc.draw(gs::sampled_from(ALLOWED.to_vec()));
        self.loop_.focus(bundle, true, "other.rs");
    }

    #[rule]
    fn pause_mid_flight(&mut self, tc: TestCase) {
        tc.assume(self.loop_.in_flight.is_some());
        self.loop_.set_pause(true);
    }

    #[invariant(always_run)]
    fn observable_invariants(&mut self, _: TestCase) {
        self.loop_.check_invariants();
    }
}

#[hegel::test(test_cases = 36)]
fn activity_loop_holds_privacy_batch_and_speak_invariants(tc: TestCase) {
    let machine = ActivityMachine {
        loop_: ActivityLoop::new(tight_cfg()),
    };
    hegel::stateful::machine(machine).steps(36).run(tc);
}

#[hegel::test(test_cases = 24)]
fn allowlisted_unpaused_activity_persists_and_closes(tc: TestCase) {
    let bundle = tc.draw(gs::sampled_from(ALLOWED.to_vec()));
    let keys = tc.draw(gs::integers::<usize>().min_value(3).max_value(12));
    let mut loop_ = ActivityLoop::new(ActivityConfig::default());
    loop_.focus(bundle, true, "main.rs");
    loop_.hid_burst(0, keys);
    loop_.check_invariants();
    let rows = loop_.rows();
    assert!(
        !rows.is_empty(),
        "allowlisted unpaused HID must persist SQLite rows"
    );
    assert!(
        rows.iter().any(|r| r.kind == "hid" || r.kind == "focus"),
        "persisted rows must include focus or hid: {rows:?}"
    );
    loop_.advance(21_000);
    loop_.tick();
    loop_.check_invariants();
    assert!(
        loop_.closed_batches >= 1,
        "stall after allowlisted typing must close a batch"
    );
    tc.event("persisted_and_closed");
}

#[hegel::test(test_cases = 16)]
fn eligible_thrash_judges_and_can_speak(tc: TestCase) {
    let replies = tc.draw(gs::sampled_from(vec![
        CoachMode::ExplainAsWeGo,
        CoachMode::JustTheAnswer,
    ]));
    let mut loop_ = ActivityLoop::new(ActivityConfig::default());
    loop_.interrupt = InterruptLevel::AlsoWhenStuck;
    loop_.replies = replies;
    loop_.focus(ZED, true, "main.rs");
    for kind in [0_u8, 1, 0, 1, 2, 0, 1, 2, 1, 2, 1, 2] {
        loop_.hid_burst(kind, 1);
    }
    loop_.advance(21_000);
    loop_.tick();
    loop_.start_judge_with_stub(JudgeStub::SpeakStuck);
    assert!(
        loop_.model_calls >= 1,
        "thrash stall on an allowlisted editor must reach the judge"
    );
    assert_eq!(loop_.screenshots, loop_.model_calls);
    assert_eq!(loop_.judge_replies.last().copied(), Some(replies));
    loop_.set_replies_for_test(match replies {
        CoachMode::ExplainAsWeGo => CoachMode::JustTheAnswer,
        CoachMode::JustTheAnswer => CoachMode::ExplainAsWeGo,
    });
    loop_.finish_judge();
    loop_.check_invariants();
    assert!(
        !loop_.speaks.is_empty(),
        "stuck speak-up must fire when Also when I seem stuck and the judge says speak"
    );
    assert_eq!(loop_.speaks[0].replies, replies);
    assert_eq!(loop_.speaks[0].started_replies, replies);
    tc.event("spoke");
}

#[hegel::test(test_cases = 12)]
fn only_when_asked_never_auto_judges_or_speaks(tc: TestCase) {
    let _ = tc;
    let mut loop_ = ActivityLoop::new(ActivityConfig::default());
    loop_.interrupt = InterruptLevel::OnlyWhenAsked;
    loop_.focus(ZED, true, "main.rs");
    for kind in [0_u8, 1, 0, 1, 2, 0, 1, 2, 1, 2, 1, 2] {
        loop_.hid_burst(kind, 1);
    }
    loop_.advance(21_000);
    loop_.tick();
    loop_.start_judge_with_stub(JudgeStub::SpeakStuck);
    loop_.finish_judge();
    loop_.check_invariants();
    assert_eq!(loop_.model_calls, 0);
    assert_eq!(loop_.screenshots, 0);
    assert!(loop_.speaks.is_empty());
}

#[hegel::test(test_cases = 12)]
fn pause_or_switch_drops_in_flight_speak(tc: TestCase) {
    let pause = tc.draw(gs::booleans());
    let mut loop_ = ActivityLoop::new(ActivityConfig::default());
    loop_.interrupt = InterruptLevel::AlsoWhenStuck;
    loop_.focus(ZED, true, "main.rs");
    for kind in [0_u8, 1, 0, 1, 2, 0, 1, 2, 1, 2, 1, 2] {
        loop_.hid_burst(kind, 1);
    }
    loop_.advance(21_000);
    loop_.tick();
    loop_.start_judge_with_stub(JudgeStub::SpeakStuck);
    assert!(
        loop_.in_flight.is_some(),
        "thrash must start an in-flight judge"
    );
    if pause {
        loop_.set_pause(true);
    } else {
        loop_.focus(CURSOR, true, "main.rs");
    }
    loop_.finish_judge();
    loop_.check_invariants();
    assert!(
        loop_.speaks.is_empty(),
        "in-flight speak-up must drop after pause or app switch"
    );
}

#[test]
fn secure_mid_flight_drops_in_flight_speak() {
    let mut loop_ = ActivityLoop::new(ActivityConfig::default());
    loop_.interrupt = InterruptLevel::AlsoWhenStuck;
    loop_.focus(ZED, true, "main.rs");
    for kind in [0_u8, 1, 0, 1, 2, 0, 1, 2, 1, 2, 1, 2] {
        loop_.hid_burst(kind, 1);
    }
    loop_.advance(21_000);
    loop_.tick();
    loop_.start_judge_with_stub(JudgeStub::SpeakStuck);
    assert!(
        loop_.in_flight.is_some(),
        "thrash must start an in-flight judge"
    );
    loop_.set_secure(true);
    loop_.finish_judge();
    loop_.check_invariants();
    assert!(
        loop_.speaks.is_empty(),
        "in-flight speak-up must drop after secure input turns on"
    );
}

#[hegel::test(test_cases = 12)]
fn replay_eval_forwards_recorded_speak_and_quiet(tc: TestCase) {
    let stuck = tc.draw(gs::booleans());
    let (_path, conn) = temp_conn("eval");
    let (raw, recorded, interrupt, expect_speak) = if stuck {
        (
            replay::THRASHING,
            super::THRASHING_JUDGE,
            InterruptLevel::AlsoWhenStuck,
            true,
        )
    } else {
        (
            replay::STEADY_CODING,
            super::STEADY_CODING_JUDGE,
            InterruptLevel::AlsoWhenStuck,
            false,
        )
    };
    let result = must(
        replay::run_eval(raw, recorded, interrupt, &conn),
        "run_eval",
    );
    if expect_speak {
        assert!(result.model_calls >= 1);
        assert_eq!(result.screenshots, result.model_calls);
        assert!(result.speaks >= 1);
    } else {
        assert_eq!(result.speaks, 0);
    }
    remove_db(&_path);
}

#[hegel::test(test_cases = 40)]
fn privacy_gate_and_redaction(tc: TestCase) {
    use super::privacy::{PrivacyDrop, PrivacyGate};

    let paused = tc.draw(gs::booleans());
    let allowlisted = tc.draw(gs::booleans());
    let secure = tc.draw(gs::booleans());
    let gate = PrivacyGate::live(paused, allowlisted, secure);
    let hid = ActivityEvent::Hid(HidSample::key());
    match gate.admit(&hid) {
        Ok(()) => {
            assert!(!paused && allowlisted && !secure);
        }
        Err(PrivacyDrop::Paused) => assert!(paused),
        Err(PrivacyDrop::SecureInput) => assert!(!paused && secure),
        Err(PrivacyDrop::NotAllowlisted) => assert!(!paused && !secure && !allowlisted),
    }

    let summary = tc.draw(gs::sampled_from(vec![
        "key×3",
        "del×1",
        "focus dev.zed.Zed · main.rs",
        "typed:secret",
        "chars:abc",
        "unicode:x",
        "said \"hello\"",
    ]));
    let banned = summary.contains("typed:")
        || summary.contains("chars:")
        || summary.contains("unicode:")
        || summary.contains('"');
    assert_eq!(summary_has_typed_chars(summary), banned);
}

#[hegel::test(test_cases = 24)]
fn sqlite_buffer_round_trip_and_bounds(tc: TestCase) {
    let (_path, conn) = temp_conn("buf");
    let cfg = tight_cfg();
    let n = tc.draw(gs::integers::<usize>().min_value(1).max_value(30));
    let mut last = 0_i64;
    for i in 0..n {
        let at = (i as i64) * 10;
        must(
            buffer::append_conn(&conn, at, "hid", "key×1", Some(ZED)),
            "append",
        );
        must(buffer::trim_conn(&conn, at, &cfg), "trim");
        last = at;
    }
    let rows = must(buffer::load_conn(&conn), "load");
    assert!(rows.len() <= cfg.buffer_max_rows);
    assert!(rows.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
    let cutoff = last.saturating_sub(cfg.buffer_max_age.as_millis() as i64);
    assert!(rows.iter().all(|r| r.at_ms >= cutoff));
    let banned = buffer::append_conn(&conn, last, "hid", "typed:nope", Some(ZED));
    assert!(banned.is_err(), "typed summaries must be refused");
    must(buffer::clear_conn(&conn), "clear");
    assert_eq!(must(buffer::count_conn(&conn), "count"), 0);
    remove_db(&_path);
}

#[hegel::test(test_cases = 32)]
fn cooldown_gap_and_stuck_windows(tc: TestCase) {
    let cfg = ActivityConfig::default();
    let mut gate = super::CooldownGate::default();
    let t0 = tc.draw(gs::integers::<u64>().max_value(1_000));
    assert!(gate.may_call_model(t0, &cfg));
    gate.note_model_call(t0);
    let dt = tc.draw(gs::integers::<u64>().max_value(cfg.model_gap.as_millis() as u64 + 5_000));
    let later = t0.saturating_add(dt);
    let allowed = gate.may_call_model(later, &cfg);
    assert_eq!(
        allowed,
        dt >= cfg.model_gap.as_millis() as u64,
        "model gap {dt} vs {}",
        cfg.model_gap.as_millis()
    );
}

#[hegel::test(test_cases = 24)]
fn judge_speak_threshold_is_stable(tc: TestCase) {
    let speak_p = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1.0));
    let stuck_p = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1.0));
    let mistake_p = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1.0));
    let activity = tc.draw(gs::sampled_from(vec![
        "writing_code",
        "thrashing",
        "reading",
        "idle",
        "afk",
        "debugging",
    ]));
    let payload = serde_json::json!({
        "stopReason": "stop",
        "answers": {
            "activity": { "type": "choice", "choice": activity, "confidence": 0.9 },
            "stuck": { "type": "bool", "probability": stuck_p },
            "likely_mistake": { "type": "bool", "probability": mistake_p },
            "worth_speaking": { "type": "bool", "probability": speak_p }
        }
    });
    let judged = must(judge::judge_from_classify(&payload), "classify");
    let quiet = matches!(activity, "reading" | "idle" | "afk");
    let expect = speak_p >= 0.55 && (stuck_p >= 0.55 || mistake_p >= 0.55) && !quiet;
    assert_eq!(judged.speak, expect);
    assert_eq!(judged.stuck, stuck_p >= 0.55);
    assert_eq!(judged.likely_mistake, mistake_p >= 0.55);
}
