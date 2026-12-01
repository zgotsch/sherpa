//! OpenAI client stubs: Decisions API as control plane, thin commentary when speaking.

#![allow(dead_code)] // scaffold API surface for phases 4–5

pub mod commentary;
pub mod decisions;
pub mod types;

pub use commentary::{CommentaryClient, CommentaryRequest, StubCommentaryClient};
pub use decisions::{DecisionsClient, SpeakDecision, StubDecisionsClient};
pub use types::DecisionsRequest;
