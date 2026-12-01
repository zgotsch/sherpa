//! Thin commentary generation after Decisions says speak (and/or highlight).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::attention::AttentionRegion;

use super::decisions::SpeakDecision;

#[derive(Debug, Clone, Serialize)]
pub struct CommentaryRequest {
    pub model: String,
    pub input: Value,
}

/// Structured coach reply: spoken/text blurb plus optional attention region.
#[derive(Debug, Clone, PartialEq)]
pub struct CoachReply {
    pub comment: String,
    pub attention: Option<AttentionRegion>,
}

#[derive(Debug, Deserialize)]
struct CoachReplyJson {
    #[serde(default)]
    comment: String,
    #[serde(default)]
    attention: Option<Value>,
}

impl CommentaryRequest {
    pub fn tech_lead_blurb(
        image_data_url: &str,
        app_label: &str,
        decision: &SpeakDecision,
    ) -> Self {
        let (situation, want_comment, want_highlight) = match decision {
            SpeakDecision::Speak {
                situation,
                highlight,
                ..
            } => (situation.as_str(), true, *highlight),
            SpeakDecision::Skip {
                highlight: true, ..
            } => ("highlight", false, true),
            SpeakDecision::Skip {
                highlight: false, ..
            } => ("general", false, false),
        };

        let task = match (want_comment, want_highlight) {
            (true, true) => "Write a short pair-coach comment AND name the on-screen region \
                that deserves a brief highlight.",
            (true, false) => "Write a short pair-coach comment. Set attention to null.",
            (false, true) => "Do not lecture. Set comment to an empty string and return only \
                the on-screen region that should be highlighted.",
            (false, false) => "Return {\"comment\":\"\",\"attention\":null}.",
        };

        Self {
            // Generation model is separate from Decisions (control plane).
            model: "gpt-4.1-mini".into(),
            input: json!([
                {
                    "role": "developer",
                    "content": "You are a calm tech lead pairing with a strong engineer. \
                        Speak in 1–3 short sentences when commenting. No shame, no style nits, \
                        no lectures. Notice intent and project shape. Do not mention that you \
                        are an AI or that you saw a screenshot.\n\n\
                        Respond with ONLY compact JSON (no markdown fences):\n\
                        {\"comment\":\"...\",\"attention\":null|{\"x\":0-1,\"y\":0-1,\"w\":0-1,\"h\":0-1}}\n\
                        attention is a normalized rect in the screenshot (origin top-left) \
                        covering the thing you want highlighted, or null."
                },
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "input_text",
                            "text": format!(
                                "App: {app_label}. Situation class: {situation}. {task}"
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

/// Parse model output into a [`CoachReply`]. Accepts pure JSON or falls back to plain text.
pub fn parse_coach_reply(raw: &str) -> CoachReply {
    let trimmed = raw.trim();
    if let Some(reply) = try_parse_json_reply(trimmed) {
        return reply;
    }
    // Tolerate ```json fences.
    if let Some(start) = trimmed.find('{')
        && let Some(end) = trimmed.rfind('}')
        && end > start
        && let Some(reply) = try_parse_json_reply(&trimmed[start..=end])
    {
        return reply;
    }
    CoachReply {
        comment: trimmed.to_string(),
        attention: None,
    }
}

fn try_parse_json_reply(text: &str) -> Option<CoachReply> {
    let parsed: CoachReplyJson = serde_json::from_str(text).ok()?;
    let attention = parsed
        .attention
        .as_ref()
        .and_then(AttentionRegion::from_json_value);
    Some(CoachReply {
        comment: parsed.comment.trim().to_string(),
        attention,
    })
}

#[derive(Debug, Error)]
pub enum CommentaryError {
    #[error("HTTP error: {0}")]
    Http(String),
    #[error("unexpected response: {0}")]
    Unexpected(String),
}

pub trait CommentaryClient {
    fn generate(&self, request: &CommentaryRequest) -> Result<String, CommentaryError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_reply_with_attention() {
        let raw = r#"{"comment":"Check that match arm.","attention":{"x":0.1,"y":0.2,"w":0.4,"h":0.15}}"#;
        let reply = parse_coach_reply(raw);
        assert_eq!(reply.comment, "Check that match arm.");
        let Some(attn) = reply.attention else {
            panic!("expected attention region");
        };
        assert!((attn.x - 0.1).abs() < 1e-5);
        assert!((attn.w - 0.4).abs() < 1e-5);
    }

    #[test]
    fn parse_plain_text_fallback() {
        let reply = parse_coach_reply("Just look at the borrow error.");
        assert_eq!(reply.comment, "Just look at the borrow error.");
        assert!(reply.attention.is_none());
    }
}
