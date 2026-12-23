//! Deterministic activity replay. No live Mac tap, AX, or model API.

use rusqlite::Connection;
use serde::Deserialize;

use super::buffer;
use super::config::ActivityConfig;
use super::engine::{ActivityEngine, stub_judge};
use super::event::{ActivityEvent, AxHint, HidKind, HidSample};
use super::presence::Presence;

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
    // Quiet traces must not produce a speak-up candidate. PR1 stub never speaks.
    let judged_speak = engine
        .closed_batches()
        .iter()
        .any(|b| stub_judge(b, presence).speak);
    let quiet = !candidate && !judged_speak;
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
