//! Parse GenerationTask / Responses commentary JSON into a Sherpa reply.
//!
//! Features: F7 (comment text), F9 (optional attention region), optional edit proposal.

use serde::Deserialize;
use serde_json::Value;

use crate::attention::AttentionRegion;
use crate::editor_bridge::EditProposal;

/// Structured Sherpa reply: spoken/text blurb plus optional attention / edit.
#[derive(Debug, Clone, PartialEq)]
pub struct SherpaReply {
    pub comment: String,
    pub attention: Option<AttentionRegion>,
    pub edit: Option<EditProposal>,
}

#[derive(Debug, Deserialize)]
struct EditProposalJson {
    file: String,
    line: u32,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    scope: String,
    before: String,
    after: String,
}

#[derive(Debug, Deserialize)]
struct SherpaReplyJson {
    #[serde(default)]
    comment: String,
    #[serde(default)]
    attention: Option<Value>,
    #[serde(default)]
    edit: Option<EditProposalJson>,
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
        edit: None,
    }
}

fn try_parse_json_reply(text: &str) -> Option<SherpaReply> {
    let parsed: SherpaReplyJson = serde_json::from_str(text).ok()?;
    let attention = parsed
        .attention
        .as_ref()
        .and_then(AttentionRegion::from_json_value);
    let edit = parsed.edit.and_then(|e| {
        let file = e.file.trim().to_string();
        let before = e.before;
        let after = e.after;
        if file.is_empty() || e.line == 0 || before.is_empty() || after.is_empty() {
            return None;
        }
        if before == after {
            return None;
        }
        let rationale = {
            let r = e.rationale.trim();
            if r.is_empty() {
                parsed.comment.trim().to_string()
            } else {
                r.to_string()
            }
        };
        let scope = {
            let s = e.scope.trim();
            if s.is_empty() {
                format!("edits line {} only", e.line)
            } else {
                s.to_string()
            }
        };
        Some(EditProposal {
            file,
            line: e.line,
            rationale,
            scope,
            before,
            after,
        })
    });
    Some(SherpaReply {
        comment: parsed.comment.trim().to_string(),
        attention,
        edit,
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
        assert!(reply.edit.is_none());
    }

    #[test]
    fn parse_plain_text_fallback() {
        let reply = parse_sherpa_reply("Just look at the borrow error.");
        assert_eq!(reply.comment, "Just look at the borrow error.");
        assert!(reply.attention.is_none());
        assert!(reply.edit.is_none());
    }

    #[test]
    fn parse_edit_proposal() {
        let raw = r#"{"comment":"Return compare so sort gets an int.","attention":null,"edit":{"file":"day07.ml","line":8,"rationale":"List.sort needs an int.","scope":"edits line 8 only","before":"if s1 <> s2 then b1","after":"if s1 <> s2 then compare s1 s2"}}"#;
        let reply = parse_sherpa_reply(raw);
        let Some(edit) = reply.edit else {
            panic!("expected edit");
        };
        assert_eq!(edit.file, "day07.ml");
        assert_eq!(edit.line, 8);
        assert_eq!(edit.before, "if s1 <> s2 then b1");
        assert_eq!(edit.after, "if s1 <> s2 then compare s1 s2");
    }
}
