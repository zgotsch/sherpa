//! Presence vs AFK. Micro-activity means the person is still here.

use std::time::Duration;

use super::config::ActivityConfig;
use super::event::HidKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Present,
    /// Typing / thrash / error happened, then HID went quiet inside the stall window.
    Stall,
    Afk,
}

impl Presence {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Stall => "stall",
            Self::Afk => "afk",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PresenceTracker {
    last_hid_ms: Option<u64>,
    saw_edit: bool,
    saw_error: bool,
}

impl PresenceTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn note_hid(&mut self, now_ms: u64, kind: HidKind) {
        self.last_hid_ms = Some(now_ms);
        if matches!(kind, HidKind::Key) {
            self.saw_edit = true;
        }
    }

    pub fn note_error(&mut self) {
        self.saw_error = true;
    }

    pub fn stall_armed(&self) -> bool {
        self.saw_edit || self.saw_error
    }

    pub fn classify(&self, now_ms: u64, cfg: &ActivityConfig) -> Presence {
        let Some(last) = self.last_hid_ms else {
            return Presence::Present;
        };
        let idle = Duration::from_millis(now_ms.saturating_sub(last));
        if idle >= cfg.afk {
            return Presence::Afk;
        }
        if self.stall_armed() && idle >= cfg.stall {
            return Presence::Stall;
        }
        Presence::Present
    }

    /// Milliseconds until the next stall or AFK deadline, if a HID has been seen.
    pub fn next_deadline_ms(&self, now_ms: u64, cfg: &ActivityConfig) -> Option<u64> {
        let last = self.last_hid_ms?;
        let idle = now_ms.saturating_sub(last);
        let afk_ms = cfg.afk.as_millis() as u64;
        if idle >= afk_ms {
            return None;
        }
        let mut next = afk_ms - idle;
        if self.stall_armed() {
            let stall_ms = cfg.stall.as_millis() as u64;
            if idle < stall_ms {
                next = next.min(stall_ms - idle);
            }
        }
        Some(next)
    }
}
