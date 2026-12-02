//! Event-driven decide cadence with a hard minimum interval.
//!
//! Triggers (when allowlisted):
//! - focus entered / switched between allowlisted apps
//! - substantial window-title / file change
//! - idle-after-error heuristic (error-ish title stable briefly)
//! - slow heartbeat so silence isn't forever
//!
//! Pause and allowlist exits are handled by the decide loop (no observe calls).

use std::time::{Duration, Instant};

/// Hard floor between OpenAI decide attempts (events may queue until this elapses).
pub const MIN_DECIDE_INTERVAL: Duration = Duration::from_secs(25);
/// Fallback decide while continuously watching the same allowlisted focus.
pub const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(180);
/// How long an error-ish title must stay put before we nudge.
pub const ERROR_IDLE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusSnapshot {
    pub bundle_id: String,
    pub window_title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    FocusEnteredAllowlist,
    FocusSwitchedAllowlist,
    SubstantialTitleChange,
    IdleAfterErrorHint,
    Heartbeat,
}

impl Trigger {
    fn priority(self) -> u8 {
        match self {
            Self::FocusEnteredAllowlist => 50,
            Self::FocusSwitchedAllowlist => 40,
            Self::IdleAfterErrorHint => 30,
            Self::SubstantialTitleChange => 20,
            Self::Heartbeat => 10,
        }
    }
}

#[derive(Debug)]
pub struct Cadence {
    last_focus: Option<FocusSnapshot>,
    last_decide_at: Option<Instant>,
    /// Error-ish title currently being timed for idle nudge.
    error_idle: Option<(String, Instant)>,
    /// Highest-priority pending event waiting on the rate limit.
    pending: Option<Trigger>,
    min_interval: Duration,
    heartbeat: Duration,
    error_idle_for: Duration,
}

impl Default for Cadence {
    fn default() -> Self {
        Self {
            last_focus: None,
            last_decide_at: None,
            error_idle: None,
            pending: None,
            min_interval: MIN_DECIDE_INTERVAL,
            heartbeat: HEARTBEAT_INTERVAL,
            error_idle_for: ERROR_IDLE,
        }
    }
}

impl Cadence {
    pub fn reset_focus(&mut self) {
        self.last_focus = None;
        self.error_idle = None;
        // Keep pending/rate-limit so rapid leave/reenter can't spam.
    }

    /// Observe the current allowlisted focus. Returns a trigger when an event is
    /// due and the hard rate limit allows a decide.
    pub fn observe(&mut self, now: Instant, snap: FocusSnapshot) -> Option<Trigger> {
        if let Some(event) = self.detect(now, &snap) {
            self.queue(event);
        }
        self.last_focus = Some(snap);

        let pending = self.pending?;
        if !self.rate_limit_ok(now) {
            return None;
        }
        self.pending = None;
        self.last_decide_at = Some(now);
        self.error_idle = None;
        Some(pending)
    }

    /// Call after a failed decide that should not clear the same pending reason forever.
    pub fn note_decide_attempted(&mut self, now: Instant) {
        self.last_decide_at = Some(now);
    }

    fn queue(&mut self, event: Trigger) {
        match self.pending {
            Some(existing) if existing.priority() >= event.priority() => {}
            _ => self.pending = Some(event),
        }
    }

    fn rate_limit_ok(&self, now: Instant) -> bool {
        match self.last_decide_at {
            None => true,
            Some(t) => now.duration_since(t) >= self.min_interval,
        }
    }

    fn detect(&mut self, now: Instant, snap: &FocusSnapshot) -> Option<Trigger> {
        let Some(prev) = self.last_focus.clone() else {
            self.track_error_title(now, snap.window_title.as_deref());
            return Some(Trigger::FocusEnteredAllowlist);
        };

        if prev.bundle_id != snap.bundle_id {
            self.error_idle = None;
            self.track_error_title(now, snap.window_title.as_deref());
            return Some(Trigger::FocusSwitchedAllowlist);
        }

        let prev_title = normalize_title(prev.window_title.as_deref());
        let cur_title = normalize_title(snap.window_title.as_deref());

        if substantial_title_change(&prev_title, &cur_title) {
            self.track_error_title(now, snap.window_title.as_deref());
            return Some(Trigger::SubstantialTitleChange);
        }

        if let Some(idle) = self.track_error_title(now, snap.window_title.as_deref()) {
            return Some(idle);
        }

        if let Some(last) = self.last_decide_at
            && now.duration_since(last) >= self.heartbeat
        {
            return Some(Trigger::Heartbeat);
        }

        None
    }

    fn track_error_title(&mut self, now: Instant, title: Option<&str>) -> Option<Trigger> {
        let Some(raw) = title.map(str::trim).filter(|t| !t.is_empty()) else {
            self.error_idle = None;
            return None;
        };
        if !title_looks_like_error(raw) {
            self.error_idle = None;
            return None;
        }
        let key = normalize_title(Some(raw));
        match &self.error_idle {
            Some((existing, since)) if existing == &key => {
                if now.duration_since(*since) >= self.error_idle_for {
                    // One-shot: clear so we don't re-fire every poll.
                    self.error_idle = None;
                    return Some(Trigger::IdleAfterErrorHint);
                }
            }
            _ => {
                self.error_idle = Some((key, now));
            }
        }
        None
    }
}

fn normalize_title(title: Option<&str>) -> String {
    let t = title.unwrap_or("").trim();
    let mut out = String::with_capacity(t.len());
    let mut space = false;
    for ch in t.chars() {
        if ch.is_whitespace() {
            if !space && !out.is_empty() {
                out.push(' ');
                space = true;
            }
        } else {
            space = false;
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

/// Prefer the likely file / buffer token from an editor title.
fn file_token(title: &str) -> &str {
    let base = title
        .split(" — ")
        .next()
        .unwrap_or(title)
        .split(" - ")
        .next()
        .unwrap_or(title)
        .split(" – ")
        .next()
        .unwrap_or(title)
        .split(" | ")
        .next()
        .unwrap_or(title)
        .trim();
    base.rsplit(['/', '\\']).next().unwrap_or(base).trim()
}

fn substantial_title_change(prev: &str, cur: &str) -> bool {
    if prev == cur {
        return false;
    }
    if prev.is_empty() || cur.is_empty() {
        // Empty ↔ non-empty is often the window chrome catching up; treat as substantial
        // only when the non-empty side has a file-like token.
        let nonempty = if prev.is_empty() { cur } else { prev };
        return file_token(nonempty).contains('.') || file_token(nonempty).len() >= 4;
    }
    if file_token(prev) != file_token(cur) {
        return true;
    }
    // Same file token but rest of title changed a lot (e.g. project suffix).
    (prev.len() as isize - cur.len() as isize).unsigned_abs() >= 12
}

fn title_looks_like_error(title: &str) -> bool {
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
        "✖",
        "✗",
    ];
    NEEDLES.iter().any(|n| t.contains(n))
}

#[cfg(test)]
mod tests {
    //! Features: F5 (allowlist focus), F6 (cadence / rate limit).
    use super::*;

    fn snap(bundle: &str, title: Option<&str>) -> FocusSnapshot {
        FocusSnapshot {
            bundle_id: bundle.into(),
            window_title: title.map(str::to_string),
        }
    }

    #[test]
    fn first_allowlisted_focus_triggers_immediately() {
        let mut c = Cadence::default();
        let t0 = Instant::now();
        assert_eq!(
            c.observe(t0, snap("dev.zed.Zed", Some("main.rs — sherpa"))),
            Some(Trigger::FocusEnteredAllowlist)
        );
    }

    #[test]
    fn rate_limit_defers_second_event() {
        let mut c = Cadence::default();
        let t0 = Instant::now();
        assert!(c.observe(t0, snap("dev.zed.Zed", Some("a.rs"))).is_some());
        assert_eq!(
            c.observe(
                t0 + Duration::from_secs(2),
                snap("com.microsoft.VSCode", Some("b.ts"))
            ),
            None,
            "within min interval"
        );
        assert_eq!(
            c.observe(
                t0 + MIN_DECIDE_INTERVAL + Duration::from_millis(1),
                snap("com.microsoft.VSCode", Some("b.ts"))
            ),
            Some(Trigger::FocusSwitchedAllowlist)
        );
    }

    #[test]
    fn substantial_file_change_triggers() {
        let mut c = Cadence {
            min_interval: Duration::ZERO,
            ..Cadence::default()
        };
        let t0 = Instant::now();
        assert!(
            c.observe(t0, snap("dev.zed.Zed", Some("main.rs — app")))
                .is_some()
        );
        assert_eq!(
            c.observe(
                t0 + Duration::from_millis(1),
                snap("dev.zed.Zed", Some("coach.rs — app"))
            ),
            Some(Trigger::SubstantialTitleChange)
        );
    }

    #[test]
    fn trivial_title_noise_does_not_trigger() {
        assert!(!substantial_title_change(
            "main.rs — sherpa",
            "main.rs — sherpa"
        ));
        assert!(!substantial_title_change(
            "main.rs — sherpa",
            "main.rs — sherpa "
        ));
    }

    #[test]
    fn idle_after_error_title() {
        let mut c = Cadence {
            min_interval: Duration::ZERO,
            error_idle_for: Duration::from_secs(3),
            ..Cadence::default()
        };
        let t0 = Instant::now();
        assert!(
            c.observe(t0, snap("dev.zed.Zed", Some("build failed — project")))
                .is_some()
        ); // focus entered
        // Same error title, not idle yet.
        assert_eq!(
            c.observe(
                t0 + Duration::from_secs(1),
                snap("dev.zed.Zed", Some("build failed — project"))
            ),
            None
        );
        assert_eq!(
            c.observe(
                t0 + Duration::from_secs(4),
                snap("dev.zed.Zed", Some("build failed — project"))
            ),
            Some(Trigger::IdleAfterErrorHint)
        );
    }

    #[test]
    fn heartbeat_after_quiet_watch() {
        let mut c = Cadence {
            min_interval: Duration::ZERO,
            heartbeat: Duration::from_secs(10),
            ..Cadence::default()
        };
        let t0 = Instant::now();
        assert!(
            c.observe(t0, snap("dev.zed.Zed", Some("main.rs")))
                .is_some()
        );
        assert_eq!(
            c.observe(
                t0 + Duration::from_secs(11),
                snap("dev.zed.Zed", Some("main.rs"))
            ),
            Some(Trigger::Heartbeat)
        );
    }
}
