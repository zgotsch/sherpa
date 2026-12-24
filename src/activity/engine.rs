//! Event-driven activity engine: privacy → presence → mechanical batches → SQLite.

use rusqlite::Connection;

#[cfg(test)]
use super::batch::BatchKind;
use super::batch::{CloseReason, ClosedBatch, OpenBatch};
use super::buffer;
use super::config::ActivityConfig;
use super::cooldown::CooldownGate;
use super::event::{ActivityEvent, HidSample};
use super::presence::{Presence, PresenceTracker};
use super::privacy::{PrivacyDrop, PrivacyGate};

pub struct ActivityEngine {
    cfg: ActivityConfig,
    paused: bool,
    allowlisted: bool,
    secure_input: bool,
    bundle_id: Option<String>,
    title: Option<String>,
    pid: Option<i32>,
    presence: PresenceTracker,
    open: Option<OpenBatch>,
    closed: Vec<ClosedBatch>,
    cooldown: CooldownGate,
    now_ms: u64,
}

impl ActivityEngine {
    pub fn new(cfg: ActivityConfig) -> Self {
        Self {
            cfg: cfg.clamped(),
            paused: false,
            allowlisted: false,
            secure_input: false,
            bundle_id: None,
            title: None,
            pid: None,
            presence: PresenceTracker::default(),
            open: None,
            closed: Vec::new(),
            cooldown: CooldownGate::default(),
            now_ms: 0,
        }
    }

    pub fn set_secure_input(&mut self, on: bool) {
        self.secure_input = on;
    }

    pub fn presence(&self) -> Presence {
        self.presence.classify(self.now_ms, &self.cfg)
    }

    #[cfg(test)]
    pub fn closed_batches(&self) -> &[ClosedBatch] {
        &self.closed
    }

    pub fn next_deadline_ms(&self) -> Option<u64> {
        if self.paused {
            return None;
        }
        self.presence.next_deadline_ms(self.now_ms, &self.cfg)
    }

    pub fn watching_error_title(&self) -> bool {
        self.title.as_deref().is_some_and(title_looks_like_error)
    }

    /// Apply one event at `now_ms`. Pause / leave-allowlist close and can clear SQLite.
    pub fn ingest(
        &mut self,
        now_ms: u64,
        event: ActivityEvent,
        conn: Option<&Connection>,
    ) -> Result<(), String> {
        self.now_ms = now_ms;
        match event {
            ActivityEvent::Pause(true) => {
                self.paused = true;
                self.close_open(CloseReason::Pause, conn)?;
                self.presence.reset();
                self.allowlisted = false;
                if let Some(conn) = conn {
                    buffer::clear_conn(conn)?;
                }
                return Ok(());
            }
            ActivityEvent::Pause(false) => {
                self.paused = false;
                return Ok(());
            }
            _ => {}
        }

        let gate = PrivacyGate::live(self.paused, self.allowlisted, self.secure_input);
        if let Err(drop) = gate.admit(&event) {
            if matches!(drop, PrivacyDrop::NotAllowlisted)
                && matches!(
                    event,
                    ActivityEvent::Focus {
                        allowlisted: false,
                        ..
                    }
                )
            {
                self.leave_allowlist(conn)?;
            }
            return Ok(());
        }
        if let Some(conn) = conn {
            buffer::trim_conn(conn, self.now_ms as i64, &self.cfg)?;
        }

        match event {
            ActivityEvent::Tick => {
                self.on_clock(conn)?;
            }
            ActivityEvent::Hid(sample) => {
                self.on_hid(sample, conn)?;
            }
            ActivityEvent::Focus {
                bundle_id,
                title,
                pid,
                allowlisted,
            } => {
                self.on_focus(bundle_id, title, pid, allowlisted, conn)?;
            }
            ActivityEvent::Ax(hint) => {
                if self.pid.is_some() && Some(hint.pid) != self.pid {
                    return Ok(());
                }
                if let Some(batch) = self.open.as_mut() {
                    batch.note_title(hint.title.clone(), hint.error_hint);
                }
                if hint.error_hint {
                    self.presence.note_error();
                }
                if let Some(title) = hint.title {
                    self.title = Some(title);
                }
                self.persist(conn, "ax", "ax title")?;
            }
            ActivityEvent::Pause(_) => {}
        }
        self.on_clock(conn)?;
        Ok(())
    }

    fn on_hid(&mut self, sample: HidSample, conn: Option<&Connection>) -> Result<(), String> {
        self.presence.note_hid(self.now_ms, sample.kind);
        self.ensure_open();
        if let Some(batch) = self.open.as_mut() {
            batch.note_hid(self.now_ms, &sample);
            if batch.should_close_max(self.now_ms, &self.cfg) {
                self.close_open(CloseReason::Max, conn)?;
            }
        }
        let summary = hid_summary(&sample);
        self.persist(conn, "hid", &summary)?;
        Ok(())
    }

    fn on_focus(
        &mut self,
        bundle_id: String,
        title: Option<String>,
        pid: Option<i32>,
        allowlisted: bool,
        conn: Option<&Connection>,
    ) -> Result<(), String> {
        if !allowlisted {
            self.leave_allowlist(conn)?;
            return Ok(());
        }
        let switched = self.bundle_id.as_deref() != Some(bundle_id.as_str());
        if switched {
            self.close_open(CloseReason::Focus, conn)?;
        }
        self.allowlisted = true;
        self.bundle_id = Some(bundle_id.clone());
        self.title = title.clone();
        self.pid = pid;
        let error = title.as_deref().is_some_and(title_looks_like_error);
        if error {
            self.presence.note_error();
        }
        self.ensure_open();
        if let Some(batch) = self.open.as_mut() {
            batch.note_title(title.clone(), error);
        }
        let summary = match title.as_deref() {
            Some(t) if !t.is_empty() => format!("focus {bundle_id} · {t}"),
            _ => format!("focus {bundle_id}"),
        };
        self.persist(conn, "focus", &summary)?;
        Ok(())
    }

    fn leave_allowlist(&mut self, conn: Option<&Connection>) -> Result<(), String> {
        self.close_open(CloseReason::LeaveAllowlist, conn)?;
        self.allowlisted = false;
        self.bundle_id = None;
        self.title = None;
        self.pid = None;
        self.presence.reset();
        if let Some(conn) = conn {
            buffer::clear_conn(conn)?;
        }
        Ok(())
    }

    fn on_clock(&mut self, conn: Option<&Connection>) -> Result<(), String> {
        let presence = self.presence();
        if presence == Presence::Stall {
            self.close_open(CloseReason::Stall, conn)?;
        } else if presence == Presence::Afk {
            self.close_open(CloseReason::Afk, conn)?;
        }
        if let Some(batch) = self.open.as_ref()
            && batch.should_close_max(self.now_ms, &self.cfg)
        {
            self.close_open(CloseReason::Max, conn)?;
        }
        Ok(())
    }

    fn ensure_open(&mut self) {
        if self.open.is_some() || !self.allowlisted || self.paused {
            return;
        }
        let bundle = self.bundle_id.clone().unwrap_or_else(|| "unknown".into());
        self.open = Some(OpenBatch::start(self.now_ms, bundle, self.title.clone()));
    }

    fn close_open(&mut self, reason: CloseReason, conn: Option<&Connection>) -> Result<(), String> {
        let Some(batch) = self.open.take() else {
            return Ok(());
        };
        if batch.is_empty() && !matches!(reason, CloseReason::Pause | CloseReason::LeaveAllowlist) {
            return Ok(());
        }
        let presence = self.presence();
        let stalled = presence == Presence::Stall;
        let afk = presence == Presence::Afk;
        let closed = batch.close(reason, stalled, afk);
        self.persist(conn, "batch", &closed.timeline)?;
        let presence = self.presence();
        if self
            .cooldown
            .allow_candidate(self.now_ms, &self.cfg, &closed, presence)
        {
            // PR1 records the hook only. PR2 sends the judged batch to the sidecar.
            self.cooldown.note_stuck_comment(self.now_ms, &closed);
        }
        self.closed.push(closed);
        Ok(())
    }

    fn persist(&self, conn: Option<&Connection>, kind: &str, summary: &str) -> Result<(), String> {
        let Some(conn) = conn else {
            return Ok(());
        };
        buffer::append_conn(
            conn,
            self.now_ms as i64,
            kind,
            summary,
            self.bundle_id.as_deref(),
        )?;
        buffer::trim_conn(conn, self.now_ms as i64, &self.cfg)?;
        Ok(())
    }
}

fn hid_summary(sample: &HidSample) -> String {
    if sample.undo {
        "undo×1".into()
    } else if sample.delete {
        "del×1".into()
    } else {
        match sample.kind {
            super::event::HidKind::Key => "key×1".into(),
            super::event::HidKind::Scroll => "scroll×1".into(),
            super::event::HidKind::Pointer => "ptr×1".into(),
            super::event::HidKind::Click => "click×1".into(),
        }
    }
}

pub fn title_looks_like_error(title: &str) -> bool {
    let t = title.to_ascii_lowercase();
    const NEEDLES: &[&str] = &[
        "error",
        "failed",
        "failure",
        "panic",
        "diagnostic",
        "compile error",
        "build failed",
        "undefined",
        "exception",
    ];
    NEEDLES.iter().any(|n| t.contains(n))
}

/// Mechanical PR1 stand-in for the PR2 sidecar judge. Never calls a live API.
#[cfg(test)]
pub fn stub_judge(batch: &ClosedBatch, presence: Presence) -> JudgeRecord {
    if presence == Presence::Afk {
        return JudgeRecord {
            speak: false,
            reason: "afk quiet".into(),
        };
    }
    if matches!(
        batch.kind,
        BatchKind::SteadyTyping | BatchKind::Reading | BatchKind::Idle
    ) {
        return JudgeRecord {
            speak: false,
            reason: "quiet work".into(),
        };
    }
    if batch.candidate {
        return JudgeRecord {
            speak: false,
            reason: "candidate for pr2".into(),
        };
    }
    JudgeRecord {
        speak: false,
        reason: "no candidate".into(),
    }
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeRecord {
    pub speak: bool,
    pub reason: String,
}
