//! OpenAI-facing types used by Sherpa.
//!
//! Live Decisions/commentary run in the Pi Durable sidecar (`models.classify` +
//! GenerationTask). This module keeps speak/skip types and commentary parsing.

pub mod commentary;
pub mod decisions;

#[cfg(test)]
pub mod types;

pub use commentary::SherpaReply;
pub use decisions::SpeakDecision;
