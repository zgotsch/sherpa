//! Deterministic activity replay. No live Mac tap, AX, or model API.

use rusqlite::Connection;
use serde::Deserialize;

use super::buffer;
use super::config::ActivityConfig;
use super::engine::ActivityEngine;
use super::event::{ActivityEvent, AxHint, HidKind, HidSample};
use super::judge::{self, ActivityJudge};
use super::presence::Presence;
use super::speak::ladder_allows_speak;
use crate::prefs::InterruptLevel;

#[derive(Debug, Deserialize)]
pub struct ReplayFixture {
    pub name: String,
    #[serde(default)]
    pub stall_secs: Option<u64>,
    #[serde(default)]
    pub afk_secs: Option<u64>,
    pub events: Vec<ReplayEvent>,
    pub expect: ReplayExpect,
}

#[derive(Debug, Deserialize)]
pub struct ReplayEvent {
    pub t_ms: u64,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub hid: Option<String>,
    #[serde(default)]
    pub bundle_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub allowlisted: Option<bool>,
    #[serde(default)]
    pub pid: Option<i32>,
    #[serde(default)]
    pub error: Option<bool>,
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub secure: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ReplayExpect {
    pub quiet: bool,
    pub candidate: bool,
    pub presence: String,
    #[serde(default)]
    pub closed_min: Option<usize>,
}

#[derive(Debug)]
pub struct ReplayResult {
    pub name: String,
    pub presence: Presence,
    pub candidate: bool,
    pub quiet: bool,
    pub closed: usize,
    pub summaries: Vec<String>,
}

/// Replay eval driven by a recorded classify payload. Never calls a live API.
#[derive(Debug)]
pub struct EvalResult {
    pub presence: Presence,
    pub model_calls: usize,
    pub screenshots: usize,
    pub speaks: usize,
    pub last_judge: Option<ActivityJudge>,
}

pub fn parse_fixture(raw: &str) -> Result<ReplayFixture, String> {
    serde_json::from_str(raw).map_err(|e| e.to_string())
}

pub fn run_fixture(raw: &str, conn: &Connection) -> Result<ReplayResult, String> {
    let fixture = parse_fixture(raw)?;
    let mut cfg = ActivityConfig::default();
    if let Some(s) = fixture.stall_secs {
        cfg.stall = std::time::Duration::from_secs(s);
    }
    if let Some(s) = fixture.afk_secs {
        cfg.afk = std::time::Duration::from_secs(s);
    }
    buffer::ensure_schema(conn)?;
    buffer::clear_conn(conn)?;
    let mut engine = ActivityEngine::new(cfg);
    for ev in &fixture.events {
        if ev.secure == Some(true) {
            engine.set_secure_input(true);
        }
        let event = decode_event(ev)?;
        engine.ingest(ev.t_ms, event, Some(conn))?;
        if ev.secure == Some(true) {
            engine.set_secure_input(false);
        }
    }
    let presence = engine.presence();
    let candidate = engine.closed_batches().iter().any(|b| b.candidate);
    let quiet = !candidate;
    let rows = buffer::load_conn(conn)?;
    Ok(ReplayResult {
        name: fixture.name,
        presence,
        candidate,
        quiet,
        closed: engine.closed_batches().len(),
        summaries: rows.into_iter().map(|r| r.summary).collect(),
    })
}

/// Judge closed batches with a recorded model response. Screenshot only when judged.
pub fn run_eval(
    raw: &str,
    recorded: &str,
    interrupt: InterruptLevel,
    conn: &Connection,
) -> Result<EvalResult, String> {
    let fixture = parse_fixture(raw)?;
    let recorded_judge = judge::parse_recorded(recorded)?;
    let mut cfg = ActivityConfig::default();
    if let Some(s) = fixture.stall_secs {
        cfg.stall = std::time::Duration::from_secs(s);
    }
    if let Some(s) = fixture.afk_secs {
        cfg.afk = std::time::Duration::from_secs(s);
    }
    buffer::ensure_schema(conn)?;
    buffer::clear_conn(conn)?;
    let mut engine = ActivityEngine::new(cfg.clone());
    let mut model_calls = 0usize;
    let mut screenshots = 0usize;
    let mut speaks = 0usize;
    let mut last_judge = None;
    for ev in &fixture.events {
        if ev.secure == Some(true) {
            engine.set_secure_input(true);
        }
        let event = decode_event(ev)?;
        engine.ingest(ev.t_ms, event, Some(conn))?;
        if ev.secure == Some(true) {
            engine.set_secure_input(false);
        }
        let secure_input = engine.secure_input();
        let focused_bundle = engine.focused_bundle().map(str::to_string);
        let plan = crate::activity::plan_auto_judge(
            &mut engine,
            interrupt,
            ev.t_ms,
            &crate::activity::AutoJudgeEnv {
                paused: false,
                secure_input,
                blocked: false,
                focused_bundle,
            },
        );
        if let Some(batch) = plan.batch
            && plan.capture
        {
            // Screenshot only when a batch is judged.
            screenshots += 1;
            model_calls += 1;
            engine.note_model_call(ev.t_ms);
            last_judge = Some(recorded_judge.clone());
            if ladder_allows_speak(interrupt, &recorded_judge) {
                speaks += 1;
                engine.note_stuck_comment(ev.t_ms, &batch);
            }
        }
    }
    Ok(EvalResult {
        presence: engine.presence(),
        model_calls,
        screenshots,
        speaks,
        last_judge,
    })
}

fn decode_event(ev: &ReplayEvent) -> Result<ActivityEvent, String> {
    match ev.kind.as_str() {
        "tick" => Ok(ActivityEvent::Tick),
        "pause" => Ok(ActivityEvent::Pause(ev.paused.unwrap_or(true))),
        "hid" => {
            let kind = ev.hid.as_deref().unwrap_or("key");
            let mut sample = match kind {
                "key" => HidSample::key(),
                "del" | "delete" => HidSample::delete(),
                "undo" => HidSample::undo(),
                "scroll" => HidSample::scroll(),
                "ptr" | "pointer" => HidSample::pointer(),
                "click" => HidSample {
                    kind: HidKind::Click,
                    undo: false,
                    delete: false,
                    secure: false,
                },
                other => return Err(format!("unknown hid kind {other}")),
            };
            sample.secure = ev.secure.unwrap_or(false);
            Ok(ActivityEvent::Hid(sample))
        }
        "focus" => Ok(ActivityEvent::Focus {
            bundle_id: ev.bundle_id.clone().unwrap_or_default(),
            title: ev.title.clone(),
            pid: ev.pid,
            allowlisted: ev.allowlisted.unwrap_or(true),
        }),
        "ax" => Ok(ActivityEvent::Ax(AxHint {
            pid: ev.pid.unwrap_or(1),
            title: ev.title.clone(),
            error_hint: ev.error.unwrap_or(false),
        })),
        other => Err(format!("unknown event type {other}")),
    }
}

pub fn presence_label(p: Presence) -> &'static str {
    match p {
        Presence::Present => "present",
        Presence::Stall => "stall",
        Presence::Afk => "afk",
    }
}

pub const STEADY_CODING: &str = include_str!("fixtures/steady-coding-quiet.json");
pub const READING: &str = include_str!("fixtures/reading-quiet.json");
pub const THRASHING: &str = include_str!("fixtures/thrashing-candidate.json");
pub const STUCK_ERROR: &str = include_str!("fixtures/stuck-error-presence.json");
pub const AFK: &str = include_str!("fixtures/afk-quiet.json");
