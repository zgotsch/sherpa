//! Event-driven activity engine: privacy → presence → mechanical batches → SQLite.

use rusqlite::Connection;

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
    /// Test-only close history. Production keeps `pending` only.
    #[cfg(test)]
    closed: Vec<ClosedBatch>,
    pending: Vec<ClosedBatch>,
    cooldown: CooldownGate,
    now_ms: u64,
    incoming_events: u64,
    /// Last Focus identity counted. Identical polls do not raise `incoming_events`.
    last_counted_focus: Option<(String, Option<String>, Option<i32>, bool)>,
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
            #[cfg(test)]
            closed: Vec::new(),
            pending: Vec::new(),
            cooldown: CooldownGate::default(),
            now_ms: 0,
            incoming_events: 0,
            last_counted_focus: None,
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

    pub fn drain_closed(&mut self) -> Vec<ClosedBatch> {
        std::mem::take(&mut self.pending)
    }

    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    pub fn focused_bundle(&self) -> Option<&str> {
        self.bundle_id.as_deref()
    }

    pub fn secure_input(&self) -> bool {
        self.secure_input
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn incoming_events(&self) -> u64 {
        self.incoming_events
    }

    /// HID/AX always count. Focus counts only when bundle, title, pid, or allowlist changes.
    /// Repeated decide-loop polls of the same focused app must not look like live observers.
    fn note_incoming(&mut self, event: &ActivityEvent) {
        match event {
            ActivityEvent::Hid(_) | ActivityEvent::Ax(_) => {
                self.incoming_events = self.incoming_events.saturating_add(1);
            }
            ActivityEvent::Focus {
                bundle_id,
                title,
                pid,
                allowlisted,
            } => {
                let key = (bundle_id.clone(), title.clone(), *pid, *allowlisted);
                if self.last_counted_focus.as_ref() != Some(&key) {
                    self.incoming_events = self.incoming_events.saturating_add(1);
                    self.last_counted_focus = Some(key);
                }
            }
            ActivityEvent::Pause(_) | ActivityEvent::Tick => {}
        }
    }

    pub fn open_batch_events(&self) -> usize {
        self.open
            .as_ref()
            .map(|batch| batch.event_count())
            .unwrap_or(0)
    }

    pub fn cooldown(&self) -> &CooldownGate {
        &self.cooldown
    }

    pub fn note_model_call(&mut self, now_ms: u64) {
        self.cooldown.note_model_call(now_ms);
    }

    pub fn note_stuck_comment(&mut self, now_ms: u64, batch: &ClosedBatch) {
        self.cooldown.note_stuck_comment(now_ms, batch);
    }

    pub fn cfg(&self) -> &ActivityConfig {
        &self.cfg
    }

    /// Apply one event at `now_ms`. Pause / leave-allowlist close and can clear SQLite.
    pub fn ingest(
        &mut self,
        now_ms: u64,
        event: ActivityEvent,
        conn: Option<&Connection>,
    ) -> Result<(), String> {
        self.now_ms = now_ms;
        self.note_incoming(&event);
        match event {
            ActivityEvent::Pause(true) => {
                self.paused = true;
                self.close_open(CloseReason::Pause, conn)?;
                self.pending.clear();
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
        self.pending.clear();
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
        // Speak-up waits for the sidecar judge. Closing a batch never notes a comment.
        #[cfg(test)]
        {
            self.pending.push(closed.clone());
            self.closed.push(closed);
        }
        #[cfg(not(test))]
        {
            self.pending.push(closed);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::event::HidSample;

    fn close_one_batch(engine: &mut ActivityEngine) {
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
            .ingest(1, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(
                2,
                ActivityEvent::Focus {
                    bundle_id: "com.microsoft.VSCode".into(),
                    title: Some("main.rs".into()),
                    pid: Some(2),
                    allowlisted: true,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
    }

    #[test]
    fn draining_closed_batches_clears_the_pending_queue() {
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        close_one_batch(&mut engine);
        engine
            .ingest(3, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(
                4,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("other.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));

        let drained = engine.drain_closed();
        assert!(
            drained.len() >= 2,
            "focus switches should close batches, got {}",
            drained.len()
        );
        assert!(
            engine.drain_closed().is_empty(),
            "pending is the live closed-batch queue and must be empty after drain"
        );
        assert!(
            !engine.closed_batches().is_empty(),
            "test helper may keep close history that production does not retain"
        );
    }

    #[test]
    fn pause_and_leave_allowlist_clear_pending_closed_batches() {
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        close_one_batch(&mut engine);
        engine
            .ingest(3, ActivityEvent::Pause(true), None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            engine.drain_closed().is_empty(),
            "pause must clear pending closed batches"
        );

        let mut engine = ActivityEngine::new(ActivityConfig::default());
        close_one_batch(&mut engine);
        engine
            .ingest(
                3,
                ActivityEvent::Focus {
                    bundle_id: "com.apple.Safari".into(),
                    title: Some("news".into()),
                    pid: Some(9),
                    allowlisted: false,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(
            engine.drain_closed().is_empty(),
            "leaving the allowlist must clear pending closed batches"
        );
    }
}
