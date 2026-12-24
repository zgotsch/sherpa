//! Cooldown / dedupe for judged batches and stuck comments.

use super::batch::{BatchKind, ClosedBatch};
use super::config::ActivityConfig;
use super::presence::Presence;

#[derive(Debug, Default)]
pub struct CooldownGate {
    last_model_ms: Option<u64>,
    last_stuck_ms: Option<u64>,
    last_stuck_key: Option<String>,
    last_stuck_state: Option<String>,
}

impl CooldownGate {
    /// Steady typing, quiet reading, and AFK never interrupt.
    pub fn quiet_presence(kind: BatchKind, presence: Presence) -> bool {
        matches!(presence, Presence::Afk)
            || matches!(
                kind,
                BatchKind::SteadyTyping | BatchKind::Reading | BatchKind::Idle
            )
    }

    /// Quiet gate before a screenshot + judge. Also when I make a mistake still
    /// judges steady typing so a likely edit mistake can be seen; reading, idle,
    /// and AFK stay quiet.
    pub fn quiet_for_judge(
        interrupt: crate::prefs::InterruptLevel,
        kind: BatchKind,
        presence: Presence,
    ) -> bool {
        if matches!(interrupt, crate::prefs::InterruptLevel::AlsoWhenIErr)
            && matches!(kind, BatchKind::SteadyTyping)
            && !matches!(presence, Presence::Afk)
        {
            return false;
        }
        Self::quiet_presence(kind, presence)
    }

    pub fn may_call_model(&self, now_ms: u64, cfg: &ActivityConfig) -> bool {
        match self.last_model_ms {
            None => true,
            Some(t) => now_ms.saturating_sub(t) >= cfg.model_gap.as_millis() as u64,
        }
    }

    pub fn may_stuck_comment(&self, now_ms: u64, cfg: &ActivityConfig) -> bool {
        match self.last_stuck_ms {
            None => true,
            Some(t) => now_ms.saturating_sub(t) >= cfg.stuck_cooldown.as_millis() as u64,
        }
    }

    /// Same stuck spot is suppressed unless the compact state changed.
    pub fn dedupe_allows(&self, batch: &ClosedBatch) -> bool {
        !matches!(
            (&self.last_stuck_key, &self.last_stuck_state),
            (Some(key), Some(state)) if key == &batch.stuck_key && state == &batch.timeline
        )
    }

    #[cfg(test)]
    pub fn allow_candidate(
        &self,
        now_ms: u64,
        cfg: &ActivityConfig,
        batch: &ClosedBatch,
        presence: Presence,
    ) -> bool {
        if !batch.candidate {
            return false;
        }
        self.allow_judge(
            now_ms,
            cfg,
            batch,
            presence,
            crate::prefs::InterruptLevel::AlsoWhenStuck,
        )
    }

    /// Cooldown / dedupe gate used before a screenshot + model judge.
    pub fn allow_judge(
        &self,
        now_ms: u64,
        cfg: &ActivityConfig,
        batch: &ClosedBatch,
        presence: Presence,
        interrupt: crate::prefs::InterruptLevel,
    ) -> bool {
        if Self::quiet_for_judge(interrupt, batch.kind, presence) {
            return false;
        }
        self.may_call_model(now_ms, cfg)
            && self.may_stuck_comment(now_ms, cfg)
            && self.dedupe_allows(batch)
    }

    pub fn note_model_call(&mut self, now_ms: u64) {
        self.last_model_ms = Some(now_ms);
    }

    pub fn note_stuck_comment(&mut self, now_ms: u64, batch: &ClosedBatch) {
        self.last_stuck_ms = Some(now_ms);
        self.last_stuck_key = Some(batch.stuck_key.clone());
        self.last_stuck_state = Some(batch.timeline.clone());
        self.last_model_ms = Some(now_ms);
    }
}
