//! Decide-loop brain harness boundary.
//!
//! Always **Pi Durable**: Decisions via `models.classify` (Codemode harness API /
//! openai-decisions) inside durable task `sherpa.decide-turn`. The Rune app
//! auto-spawns/supervises `harness/pi-durable` (SQLite). There is no Direct /
//! `SHERPA_HARNESS` escape hatch.

pub mod pi_durable;
pub mod sidecar;

use crate::activity::ActivityJudge;
use crate::openai::{SherpaReply, SpeakDecision};

/// One decide/comment turn for an allowlisted capture.
pub trait DecideBrain: Send {
    fn decide_and_maybe_comment(
        &self,
        image_data_url: &str,
        app_label: &str,
        window_title: Option<&str>,
        force_speak: bool,
        user_question: Option<&str>,
        your_place: Option<&str>,
    ) -> Result<(SpeakDecision, Option<SherpaReply>), String>;

    /// Judge a closed mechanical batch. Screenshot is captured only for this call.
    fn judge_activity(
        &self,
        request: &JudgeRequest<'_>,
    ) -> Result<(ActivityJudge, Option<SherpaReply>), String>;
}

/// Inputs for one sidecar activity judgment.
pub struct JudgeRequest<'a> {
    pub image_data_url: &'a str,
    pub batch_timeline: &'a str,
    pub recent_timeline: &'a [String],
    pub app_label: &'a str,
    pub window_title: Option<&'a str>,
    pub presence: &'a str,
    pub your_place: Option<&'a str>,
    pub coach_mode: crate::prefs::CoachMode,
}

/// Build the only decide brain: Pi Durable (sidecar auto-spawned on first use).
pub fn brain(api_key: String) -> Box<dyn DecideBrain> {
    Box::new(pi_durable::PiDurableBrain::from_env(api_key))
}

/// Warm the Durable sidecar early (decide-loop thread startup).
pub fn warm_sidecar(api_key: Option<&str>) {
    match sidecar::supervisor().ensure_running(api_key) {
        Ok(()) => eprintln!(
            "sherpa: pi-durable ready at {}",
            sidecar::supervisor().base_url()
        ),
        Err(err) => eprintln!("sherpa: pi-durable sidecar not ready yet: {err}"),
    }
}
