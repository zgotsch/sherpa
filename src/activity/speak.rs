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
    if CooldownGate::quiet_for_judge(interrupt, batch.kind, presence) {
        return false;
    }
    if !batch_worth_judging(interrupt, batch) {
        return false;
    }
    cooldown.allow_judge(now_ms, cfg, batch, presence, interrupt)
}

fn batch_has_meaningful_edits(batch: &ClosedBatch) -> bool {
    matches!(
        batch.kind,
        BatchKind::SteadyTyping | BatchKind::Thrash | BatchKind::Error
    ) || batch.timeline.contains("key×")
        || batch.timeline.contains("del×")
        || batch.timeline.contains("undo×")
}

fn batch_worth_judging(interrupt: InterruptLevel, batch: &ClosedBatch) -> bool {
    match interrupt {
        InterruptLevel::OnlyWhenAsked => false,
        InterruptLevel::AlsoWhenStuck => batch.candidate,
        InterruptLevel::AlsoWhenIErr => {
            batch.candidate
                || matches!(
                    batch.kind,
                    BatchKind::Thrash | BatchKind::Error | BatchKind::SteadyTyping
                )
                || batch_has_meaningful_edits(batch)
        }
    }
}

/// Speak trigger for card tags. Activity labels such as `thrashing` are not
/// `stuck` / `error`, so stuck speak-ups must pass the trigger instead.
pub fn speak_situation_for_tag(judge: &ActivityJudge) -> &'static str {
    if judge.stuck {
        "stuck"
    } else if judge.likely_mistake {
        "error"
    } else {
        "exploring"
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
            bundle_id: "dev.zed.Zed".into(),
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
            InterruptLevel::AlsoWhenStuck,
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
            InterruptLevel::AlsoWhenIErr,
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
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &batch(BatchKind::SteadyTyping, false),
            Presence::Afk,
            &gate,
            0,
            &cfg,
        ));
    }

    #[test]
    fn mistake_ladder_judges_steady_typing_edits() {
        let cfg = ActivityConfig::default();
        let gate = CooldownGate::default();
        let typing = ClosedBatch {
            timeline: "app=dev.zed.Zed title=main.rs key×12 close=Stall".into(),
            bundle_id: "dev.zed.Zed".into(),
            reason: CloseReason::Stall,
            kind: BatchKind::SteadyTyping,
            candidate: false,
            stuck_key: "dev.zed.Zed|main.rs|SteadyTyping".into(),
        };
        assert!(should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &typing,
            Presence::Stall,
            &gate,
            0,
            &cfg,
        ));
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenStuck,
            &typing,
            Presence::Stall,
            &gate,
            0,
            &cfg,
        ));
        let mut cooled = CooldownGate::default();
        cooled.note_model_call(0);
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &typing,
            Presence::Stall,
            &cooled,
            1_000,
            &cfg,
        ));
        assert!(should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &typing,
            Presence::Stall,
            &cooled,
            cfg.model_gap.as_millis() as u64,
            &cfg,
        ));
        let mut spoken = CooldownGate::default();
        spoken.note_stuck_comment(0, &typing);
        assert!(!should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &typing,
            Presence::Stall,
            &spoken,
            cfg.stuck_cooldown.as_millis() as u64,
            &cfg,
        ));
        let changed = ClosedBatch {
            timeline: "app=dev.zed.Zed title=main.rs key×18 close=Stall".into(),
            ..typing.clone()
        };
        assert!(should_judge_batch(
            InterruptLevel::AlsoWhenIErr,
            &changed,
            Presence::Stall,
            &spoken,
            cfg.stuck_cooldown.as_millis() as u64,
            &cfg,
        ));
    }

    #[test]
    fn stuck_speak_ups_tag_nudge() {
        let stuck = judge(true, false, true);
        assert_eq!(stuck.activity, "thrashing");
        assert_eq!(
            crate::interactions::SpeakTag::from_speak(&stuck.activity, false, false).label(),
            "Answer"
        );
        assert_eq!(
            crate::interactions::SpeakTag::from_speak(speak_situation_for_tag(&stuck), false, false),
            crate::interactions::SpeakTag::Nudge
        );
        let mistake = judge(false, true, true);
        assert_eq!(
            crate::interactions::SpeakTag::from_speak(
                speak_situation_for_tag(&mistake),
                false,
                false
            ),
            crate::interactions::SpeakTag::Mistake
        );
    }
}
