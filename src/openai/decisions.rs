//! Decisions API client trait + stub (no network in scaffold).

use thiserror::Error;

use super::types::{DecisionAnswer, DecisionsRequest, DecisionsResponse};

#[derive(Debug, Clone, PartialEq)]
pub enum SpeakDecision {
    Speak { situation: String, confidence: f64 },
    Skip { reason: String },
}

#[derive(Debug, Error)]
pub enum DecisionsError {
    #[error("API key missing")]
    MissingApiKey,
    #[error("HTTP not wired in scaffold: {0}")]
    Stub(String),
    #[error("unexpected response: {0}")]
    Unexpected(String),
}

pub trait DecisionsClient {
    fn decide(&self, request: &DecisionsRequest) -> Result<DecisionsResponse, DecisionsError>;
}

#[derive(Debug, Default)]
pub struct StubDecisionsClient;

impl DecisionsClient for StubDecisionsClient {
    fn decide(&self, request: &DecisionsRequest) -> Result<DecisionsResponse, DecisionsError> {
        // Keeps the call shape honest without leaving the machine.
        let _body = request
            .to_json()
            .map_err(|e| DecisionsError::Unexpected(e.to_string()))?;
        Err(DecisionsError::Stub(
            "POST https://api.openai.com/v1/decisions not wired yet".into(),
        ))
    }
}

/// Interpret Decisions answers into a speak/skip gate for the companion loop.
pub fn interpret_speak_gate(response: &DecisionsResponse) -> SpeakDecision {
    let mut speak_p = 0.0;
    let mut situation = "unknown".to_string();
    let mut situation_conf = 0.0;

    for answer in &response.answers {
        match answer {
            DecisionAnswer::Predicate { name, probability } => {
                if name.as_deref() == Some("worth_commenting") {
                    speak_p = *probability;
                }
            }
            DecisionAnswer::Choice {
                name,
                choice,
                confidence,
            } => {
                if name.as_deref() == Some("situation") {
                    situation = match choice {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    situation_conf = *confidence;
                }
            }
            DecisionAnswer::Refusal { .. } => {
                return SpeakDecision::Skip {
                    reason: "decisions refused".into(),
                };
            }
        }
    }

    // Conservative scaffold threshold; tune in dogfood.
    if speak_p >= 0.65 {
        SpeakDecision::Speak {
            situation,
            confidence: situation_conf.max(speak_p),
        }
    } else {
        SpeakDecision::Skip {
            reason: format!("worth_commenting={speak_p:.2}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openai::types::{DecisionAnswer, DecisionsResponse};

    #[test]
    fn speak_gate_json_shape_includes_image_and_questions() {
        let req = DecisionsRequest::speak_gate(
            "data:image/png;base64,aaa",
            "Zed",
            Some("main.rs"),
        );
        let Ok(json) = req.to_json() else {
            panic!("speak-gate JSON should serialize");
        };
        assert!(json.contains("gpt-6-luna"));
        assert!(json.contains("worth_commenting"));
        assert!(json.contains("input_image"));
    }

    #[test]
    fn interpret_prefers_silence_below_threshold() {
        let response = DecisionsResponse {
            model: "gpt-6-luna".into(),
            answers: vec![
                DecisionAnswer::Predicate {
                    name: Some("worth_commenting".into()),
                    probability: 0.2,
                },
                DecisionAnswer::Choice {
                    name: Some("situation".into()),
                    choice: serde_json::json!("flow"),
                    confidence: 0.9,
                },
            ],
        };
        assert!(matches!(
            interpret_speak_gate(&response),
            SpeakDecision::Skip { .. }
        ));
    }
}
