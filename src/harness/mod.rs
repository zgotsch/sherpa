//! Decide-loop brain harness boundary.
//!
//! Always **Pi Durable**: Decisions via `models.classify` (Codemode harness API /
//! openai-decisions) inside durable task `sherpa.decide-turn`. The Rune app
//! auto-spawns/supervises `harness/pi-durable` (SQLite). There is no Direct /
//! `SHERPA_HARNESS` escape hatch.

pub mod pi_durable;
pub mod sidecar;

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
