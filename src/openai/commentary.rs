//! Thin commentary generation after Decisions says speak.

use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;

use super::decisions::SpeakDecision;

#[derive(Debug, Clone, Serialize)]
pub struct CommentaryRequest {
    pub model: String,
    pub input: Value,
}

impl CommentaryRequest {
    pub fn tech_lead_blurb(
        image_data_url: &str,
        app_label: &str,
        decision: &SpeakDecision,
    ) -> Self {
        let situation = match decision {
            SpeakDecision::Speak { situation, .. } => situation.as_str(),
            SpeakDecision::Skip { .. } => "general",
        };
        Self {
            // Generation model is intentionally separate from Decisions; pick later.
            model: "gpt-5.4-mini".into(),
            input: json!([
                {
                    "role": "developer",
                    "content": "You are a calm tech lead pairing with a strong engineer. \
                        Speak in 1–3 short sentences. No shame, no style nits, no lectures. \
                        Notice intent and project shape."
                },
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "input_text",
                            "text": format!(
                                "App: {app_label}. Situation class: {situation}. \
                                 Write one short pair-coach comment."
                            )
                        },
                        {
                            "type": "input_image",
                            "image_url": image_data_url,
                            "detail": "low"
                        }
                    ]
                }
            ]),
        }
    }
}

#[derive(Debug, Error)]
pub enum CommentaryError {
    #[error("API key missing")]
    MissingApiKey,
    #[error("HTTP not wired in scaffold: {0}")]
    Stub(String),
}

pub trait CommentaryClient {
    fn generate(&self, request: &CommentaryRequest) -> Result<String, CommentaryError>;
}

#[derive(Debug, Default)]
pub struct StubCommentaryClient;

impl CommentaryClient for StubCommentaryClient {
    fn generate(&self, request: &CommentaryRequest) -> Result<String, CommentaryError> {
        let _ = serde_json::to_string(request);
        Err(CommentaryError::Stub(
            "OpenAI generation call not wired yet".into(),
        ))
    }
}
