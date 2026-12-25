//! Mechanical batching: fold HID bursts into compact timeline strings.

use super::config::ActivityConfig;
use super::event::{HidKind, HidSample};
use super::privacy::summary_has_typed_chars;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Pause,
    Focus,
    Max,
    Stall,
    Afk,
    LeaveAllowlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchKind {
    SteadyTyping,
    Reading,
    Thrash,
    Error,
    Idle,
}

#[derive(Debug, Clone)]
pub struct ClosedBatch {
    pub timeline: String,
    pub bundle_id: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub reason: CloseReason,
    pub kind: BatchKind,
    pub candidate: bool,
    pub stuck_key: String,
}

#[derive(Debug, Default)]
struct Counts {
    keys: u32,
    deletes: u32,
    undos: u32,
    scrolls: u32,
    pointers: u32,
    clicks: u32,
}

impl Counts {
    fn hid_total(&self) -> u32 {
        self.keys + self.deletes + self.undos + self.scrolls + self.pointers + self.clicks
    }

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

#[derive(Debug)]
pub struct OpenBatch {
    started_ms: u64,
    last_ms: u64,
    bundle_id: String,
    title: Option<String>,
    error: bool,
    counts: Counts,
    events: usize,
}

impl OpenBatch {
    pub fn start(now_ms: u64, bundle_id: String, title: Option<String>) -> Self {
        Self {
            started_ms: now_ms,
            last_ms: now_ms,
            bundle_id,
            title,
            error: false,
            counts: Counts::default(),
            events: 0,
        }
    }

    pub fn note_hid(&mut self, now_ms: u64, sample: &HidSample) {
        self.last_ms = now_ms;
        self.counts.fold(sample);
        self.events += 1;
    }

    pub fn note_title(&mut self, title: Option<String>, error: bool) {
        if title.is_some() {
            self.title = title;
        }
        if error {
            self.error = true;
        }
    }

    pub fn should_close_max(&self, now_ms: u64, cfg: &ActivityConfig) -> bool {
        self.events >= cfg.batch_max_events
            || now_ms.saturating_sub(self.started_ms) >= cfg.batch_max.as_millis() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.events == 0 && !self.error
    }

    pub fn event_count(&self) -> usize {
        self.events
    }

    pub fn close(self, reason: CloseReason, stalled: bool, afk: bool) -> ClosedBatch {
        let kind = classify(&self.counts, self.error);
        let candidate = !afk && stalled && matches!(kind, BatchKind::Thrash | BatchKind::Error);
        let timeline = compact_timeline(&self, reason);
        debug_assert!(!summary_has_typed_chars(&timeline));
        let stuck_key = format!(
            "{}|{}|{:?}",
            self.bundle_id,
            self.title.as_deref().unwrap_or(""),
            kind
        );
        ClosedBatch {
            timeline,
            bundle_id: self.bundle_id,
            reason,
            kind,
            candidate,
            stuck_key,
        }
    }
}

fn classify(counts: &Counts, error: bool) -> BatchKind {
    if error {
        return BatchKind::Error;
    }
    let edits = counts.deletes + counts.undos;
    let typed = counts.keys + edits;
    if edits >= 6 || (typed > 0 && edits * 5 >= typed * 2) {
        return BatchKind::Thrash;
    }
    if counts.keys >= 8 && edits * 5 < counts.keys {
        return BatchKind::SteadyTyping;
    }
    if counts.keys < 4 && (counts.scrolls + counts.pointers + counts.clicks) > 0 {
        return BatchKind::Reading;
    }
    if counts.hid_total() == 0 {
        return BatchKind::Idle;
    }
    if counts.keys >= 4 {
        BatchKind::SteadyTyping
    } else {
        BatchKind::Idle
    }
}

fn compact_timeline(batch: &OpenBatch, reason: CloseReason) -> String {
    let mut parts = Vec::new();
    parts.push(format!("app={}", batch.bundle_id));
    if let Some(title) = batch.title.as_deref().filter(|t| !t.is_empty()) {
        parts.push(format!("title={title}"));
    }
    if batch.counts.keys > 0 {
        parts.push(format!("key×{}", batch.counts.keys));
    }
    if batch.counts.deletes > 0 {
        parts.push(format!("del×{}", batch.counts.deletes));
    }
    if batch.counts.undos > 0 {
        parts.push(format!("undo×{}", batch.counts.undos));
    }
    if batch.counts.scrolls > 0 {
        parts.push(format!("scroll×{}", batch.counts.scrolls));
    }
    if batch.counts.pointers > 0 {
        parts.push(format!("ptr×{}", batch.counts.pointers));
    }
    if batch.counts.clicks > 0 {
        parts.push(format!("click×{}", batch.counts.clicks));
    }
    if batch.error {
        parts.push("error".into());
    }
    parts.push(format!("close={reason:?}"));
    parts.join(" ")
}
