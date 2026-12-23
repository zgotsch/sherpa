//! Speak-up ladder over judged batches. Labels stay Only when I ask /
//! Also when I seem stuck / Also when I make a mistake.

use super::batch::{BatchKind, ClosedBatch};
use super::cooldown::CooldownGate;
use super::judge::ActivityJudge;
use super::presence::Presence;
use crate::prefs::InterruptLevel;

/// Whether this closed batch may be screenshotted and judged.
pub fn should_judge_batch(
    interrupt: InterruptLevel,
    batch: &ClosedBatch,
    presence: Presence,
    cooldown: &CooldownGate,
    now_ms: u64,
    cfg: &super::config::ActivityConfig,
) -> bool {
    if matches!(interrupt, InterruptLevel::OnlyWhenAsked) {
        return false;
    }
    if CooldownGate::quiet_presence(batch.kind, presence) {
        return false;
    }
    if !batch_worth_judging(interrupt, batch) {
        return false;
    }
    cooldown.allow_judge(now_ms, cfg, batch, presence)
}

fn batch_worth_judging(interrupt: InterruptLevel, batch: &ClosedBatch) -> bool {
    match interrupt {
        InterruptLevel::OnlyWhenAsked => false,
        InterruptLevel::AlsoWhenStuck => batch.candidate,
        InterruptLevel::AlsoWhenIErr => {
            batch.candidate || matches!(batch.kind, BatchKind::Thrash | BatchKind::Error)
        }
    }
}

/// Ladder after a recorded or live judgment. Ask Sherpa always runs elsewhere.
pub fn ladder_allows_speak(interrupt: InterruptLevel, judge: &ActivityJudge) -> bool {
    match interrupt {
        InterruptLevel::OnlyWhenAsked => false,
        InterruptLevel::AlsoWhenStuck => judge.stuck && judge.speak,
        InterruptLevel::AlsoWhenIErr => (judge.stuck || judge.likely_mistake) && judge.speak,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::batch::CloseReason;
    use crate::activity::config::ActivityConfig;

    fn batch(kind: BatchKind, candidate: bool) -> ClosedBatch {
        ClosedBatch {
            timeline: "app=dev.zed.Zed del×8 close=Stall".into(),
            reason: CloseReason::Stall,
            kind,
            candidate,
            stuck_key: "dev.zed.Zed|main.rs|Thrash".into(),
        }
    }

    fn judge(stuck: bool, mistake: bool, speak: bool) -> ActivityJudge {
        ActivityJudge {
            activity: if stuck { "thrashing" } else { "writing_code" }.into(),
            stuck,
            likely_mistake: mistake,
            speak,
            reason: String::new(),
        }
    }

    #[test]
    fn only_when_asked_never_auto_judges() {
        let cfg = ActivityConfig::default();
        let gate = CooldownGate::default();
        assert!(!should_judge_batch(
            InterruptLevel::OnlyWhenAsked,
            &batch(BatchKind::Thrash, true),
            Presence::Stall,
            &gate,
            0,
            &cfg,
        ));
        assert!(!ladder_allows_speak(
            InterruptLevel::OnlyWhenAsked,
            &judge(true, true, true)
        ));
    }

    #[test]
    fn stuck_ladder_requires_stuck_judgment() {
        assert!(ladder_allows_speak(
            InterruptLevel::AlsoWhenStuck,
            &judge(true, false, true)
        ));
        assert!(!ladder_allows_speak(
            InterruptLevel::AlsoWhenStuck,
            &judge(false, true, true)
        ));
    }

    #[test]
    fn mistake_ladder_allows_stuck_or_likely_mistake() {
        assert!(ladder_allows_speak(
            InterruptLevel::AlsoWhenIErr,
            &judge(true, false, true)
        ));
        assert!(ladder_allows_speak(
            InterruptLevel::AlsoWhenIErr,
            &judge(false, true, true)
        ));
        assert!(!ladder_allows_speak(
            InterruptLevel::AlsoWhenIErr,
            &judge(false, false, true)
        ));
    }

    #[test]
    fn quiet_work_is_never_judged() {
        let cfg = ActivityConfig::default();
        let gate = CooldownGate::default();
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &batch(BatchKind::SteadyTyping, false),
            Presence::Stall,
            &gate,
            0,
            &cfg,
        ));
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenStuck,
            &batch(BatchKind::Reading, false),
            Presence::Present,
            &gate,
            0,
            &cfg,
        ));
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenStuck,
            &batch(BatchKind::Error, true),
            Presence::Afk,
            &gate,
            0,
            &cfg,
        ));
    }
}
