//! Live OpenAI HTTP clients (Decisions + Responses).

use super::commentary::{
    CoachReply, CommentaryClient, CommentaryError, CommentaryRequest, parse_coach_reply,
};
use super::decisions::{DecisionsClient, DecisionsError, SpeakDecision, interpret_speak_gate};
use super::types::{DecisionsRequest, DecisionsResponse};

#[derive(Clone)]
pub struct OpenAiClient {
    api_key: String,
    base_url: String,
}

impl OpenAiClient {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: "https://api.openai.com/v1".into(),
        }
    }

    fn post_json(&self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, String> {
        let url = format!("{}{path}", self.base_url);
        let mut response = ureq::post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .send_json(body)
            .map_err(|e| e.to_string())?;

        let status = response.status();
        let value: serde_json::Value = response
            .body_mut()
            .read_json()
            .map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {status}: {value}"));
        }
        Ok(value)
    }
}

impl DecisionsClient for OpenAiClient {
    fn decide(&self, request: &DecisionsRequest) -> Result<DecisionsResponse, DecisionsError> {
        let body =
            serde_json::to_value(request).map_err(|e| DecisionsError::Unexpected(e.to_string()))?;
        let value = self
            .post_json("/decisions", &body)
            .map_err(DecisionsError::Http)?;
        serde_json::from_value(value).map_err(|e| DecisionsError::Unexpected(e.to_string()))
    }
}

impl CommentaryClient for OpenAiClient {
    fn generate(&self, request: &CommentaryRequest) -> Result<String, CommentaryError> {
        let body = serde_json::json!({
            "model": request.model,
            "input": request.input,
            "store": false,
        });
        let value = self
            .post_json("/responses", &body)
            .map_err(CommentaryError::Http)?;
        extract_output_text(&value).ok_or_else(|| {
            CommentaryError::Unexpected(format!("no output_text in response: {value}"))
        })
    }
}

fn extract_output_text(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value.get("output_text").and_then(|v| v.as_str()) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let output = value.get("output")?.as_array()?;
    let mut chunks = Vec::new();
    for item in output {
        if item.get("type").and_then(|t| t.as_str()) != Some("message") {
            continue;
        }
        let Some(content) = item.get("content").and_then(|c| c.as_array()) else {
            continue;
        };
        for part in content {
            if part.get("type").and_then(|t| t.as_str()) == Some("output_text")
                && let Some(text) = part.get("text").and_then(|t| t.as_str())
            {
                chunks.push(text.trim().to_string());
            }
        }
    }
    let joined = chunks.join("\n").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// One-shot helper used by the coach loop.
pub fn decide_and_maybe_comment(
    client: &OpenAiClient,
    image_data_url: &str,
    app_label: &str,
    window_title: Option<&str>,
) -> Result<(SpeakDecision, Option<CoachReply>), String> {
    let req = DecisionsRequest::speak_gate(image_data_url, app_label, window_title);
    let response = client.decide(&req).map_err(|e| e.to_string())?;
    let decision = interpret_speak_gate(&response);
    if !decision.wants_comment() && !decision.wants_highlight() {
        return Ok((decision, None));
    }
    let commentary_req = CommentaryRequest::tech_lead_blurb(image_data_url, app_label, &decision);
    let raw = client.generate(&commentary_req).map_err(|e| e.to_string())?;
    let reply = parse_coach_reply(&raw);
    // If Decisions did not ask to highlight, drop any region the model invented.
    let reply = if decision.wants_highlight() {
        reply
    } else {
        CoachReply {
            attention: None,
            ..reply
        }
    };
    Ok((decision, Some(reply)))
}
