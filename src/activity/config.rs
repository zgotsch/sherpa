//! Configurable presence / batch / buffer defaults for activity tracking.

use std::time::Duration;

/// Stall window after typing, thrash, or an error hint. Clamped to 10–45s.
pub const DEFAULT_STALL: Duration = Duration::from_secs(20);
pub const MIN_STALL: Duration = Duration::from_secs(10);
pub const MAX_STALL: Duration = Duration::from_secs(45);

/// Zero-HID cutoff before presence becomes AFK. Clamped to 60–90s.
pub const DEFAULT_AFK: Duration = Duration::from_secs(75);
pub const MIN_AFK: Duration = Duration::from_secs(60);
pub const MAX_AFK: Duration = Duration::from_secs(90);

/// Close an open mechanical batch after this much wall time.
pub const DEFAULT_BATCH_MAX: Duration = Duration::from_secs(30);
/// Close an open batch after this many folded HID samples.
pub const DEFAULT_BATCH_MAX_EVENTS: usize = 64;

/// SQLite activity buffer bounds.
pub const DEFAULT_BUFFER_MAX_ROWS: usize = 400;
pub const DEFAULT_BUFFER_MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// ≥25s between model calls (hook for PR2 speak-up wiring).
pub const MODEL_GAP: Duration = Duration::from_secs(25);
/// Quiet period after a stuck comment.
pub const STUCK_COOLDOWN: Duration = Duration::from_secs(120);

#[derive(Debug, Clone)]
pub struct ActivityConfig {
    pub stall: Duration,
    pub afk: Duration,
    pub batch_max: Duration,
    pub batch_max_events: usize,
    pub buffer_max_rows: usize,
    pub buffer_max_age: Duration,
    pub model_gap: Duration,
    pub stuck_cooldown: Duration,
}

impl Default for ActivityConfig {
    fn default() -> Self {
        Self {
            stall: DEFAULT_STALL,
            afk: DEFAULT_AFK,
            batch_max: DEFAULT_BATCH_MAX,
            batch_max_events: DEFAULT_BATCH_MAX_EVENTS,
            buffer_max_rows: DEFAULT_BUFFER_MAX_ROWS,
            buffer_max_age: DEFAULT_BUFFER_MAX_AGE,
            model_gap: MODEL_GAP,
            stuck_cooldown: STUCK_COOLDOWN,
        }
    }
}

impl ActivityConfig {
    pub fn clamped(mut self) -> Self {
        self.stall = self.stall.clamp(MIN_STALL, MAX_STALL);
        self.afk = self.afk.clamp(MIN_AFK, MAX_AFK);
        if self.afk <= self.stall {
            self.afk = MIN_AFK
                .max(self.stall + Duration::from_secs(1))
                .min(MAX_AFK);
        }
        self
    }
}
