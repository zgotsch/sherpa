//! Coach “brain” harness boundary.
//!
//! **Intended path:** Pi Durable (`SHERPA_HARNESS=pi-durable`) — Decisions + commentary
//! run inside the Node sidecar as durable task `sherpa.coach-turn` (tools + GenerationTask).
//!
//! **Default path:** Direct OpenAI (`SHERPA_HARNESS=direct` or unset) — zero-config
//! in-process brain so `cargo run` / `Sherpa.app` work without starting the sidecar.
//! Direct is transitional; Durable is the real coach architecture.

use crate::openai::{CoachReply, OpenAiClient, SpeakDecision, decide_and_maybe_comment};

pub mod pi_durable;

/// One decide/comment turn for an allowlisted capture.
pub trait CoachBrain: Send {
    fn decide_and_maybe_comment(
        &self,
        image_data_url: &str,
        app_label: &str,
        window_title: Option<&str>,
    ) -> Result<(SpeakDecision, Option<CoachReply>), String>;
}

/// Transitional brain: raw OpenAI Decisions + Responses (no durable session).
pub struct DirectOpenAiBrain {
    client: OpenAiClient,
}

impl DirectOpenAiBrain {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            client: OpenAiClient::new(api_key),
        }
    }
}

impl CoachBrain for DirectOpenAiBrain {
    fn decide_and_maybe_comment(
        &self,
        image_data_url: &str,
        app_label: &str,
        window_title: Option<&str>,
    ) -> Result<(SpeakDecision, Option<CoachReply>), String> {
        decide_and_maybe_comment(&self.client, image_data_url, app_label, window_title)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessKind {
    Direct,
    PiDurable,
}

impl HarnessKind {
    pub fn from_env() -> Self {
        match std::env::var("SHERPA_HARNESS")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "pi-durable" | "pi_durable" | "durable" | "pi" => Self::PiDurable,
            _ => Self::Direct,
        }
    }
}

/// Build the active brain. Pi Durable needs the sidecar (`harness/pi-durable`) listening.
pub fn brain_from_env(api_key: String) -> Box<dyn CoachBrain> {
    match HarnessKind::from_env() {
        HarnessKind::Direct => Box::new(DirectOpenAiBrain::new(api_key)),
        HarnessKind::PiDurable => Box::new(pi_durable::PiDurableBrain::from_env(api_key)),
    }
}
