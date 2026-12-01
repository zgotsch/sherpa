//! OpenAI clients: Decisions API as control plane, thin commentary when speaking.

pub mod commentary;
pub mod decisions;
pub mod http;
pub mod types;

pub use commentary::CoachReply;
pub use decisions::SpeakDecision;
pub use http::{OpenAiClient, decide_and_maybe_comment};
