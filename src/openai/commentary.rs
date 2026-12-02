//! Parse GenerationTask / Responses commentary JSON into a Sherpa reply.
//!
//! Features: F7 (comment text), F9 (optional attention region).

use serde::Deserialize;
use serde_json::Value;

use crate::attention::AttentionRegion;

/// Structured Sherpa reply: spoken/text blurb plus optional attention region.
#[derive(Debug, Clone, PartialEq)]
pub struct SherpaReply {
    pub comment: String,
    pub attention: Option<AttentionRegion>,
}

#[derive(Debug, Deserialize)]
struct SherpaReplyJson {
    #[serde(default)]
    comment: String,
    #[serde(default)]
    attention: Option<Value>,
}

/// Parse model output into a [`SherpaReply`]. Accepts pure JSON or falls back to plain text.
pub fn parse_sherpa_reply(raw: &str) -> SherpaReply {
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
    SherpaReply {
        comment: trimmed.to_string(),
        attention: None,
    }
}

fn try_parse_json_reply(text: &str) -> Option<SherpaReply> {
    let parsed: SherpaReplyJson = serde_json::from_str(text).ok()?;
    let attention = parsed
        .attention
        .as_ref()
        .and_then(AttentionRegion::from_json_value);
    Some(SherpaReply {
        comment: parsed.comment.trim().to_string(),
        attention,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_json_reply_with_attention() {
        let raw =
            r#"{"comment":"Check that match arm.","attention":{"x":0.1,"y":0.2,"w":0.4,"h":0.15}}"#;
        let reply = parse_sherpa_reply(raw);
        assert_eq!(reply.comment, "Check that match arm.");
        let Some(attn) = reply.attention else {
            panic!("expected attention region");
        };
        assert!((attn.x - 0.1).abs() < 1e-5);
        assert!((attn.w - 0.4).abs() < 1e-5);
    }

    #[test]
    fn parse_plain_text_fallback() {
        let reply = parse_sherpa_reply("Just look at the borrow error.");
        assert_eq!(reply.comment, "Just look at the borrow error.");
        assert!(reply.attention.is_none());
    }
}
