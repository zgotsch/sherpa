//! OpenAI Decisions request/response shapes (shared with Direct tests / scaffolding).
//!
//! Live speak-gate runs in the Pi Durable sidecar (`models.classify`). These types
//! remain for JSON decoding of gate answers and unit tests — not for building
//! live `/v1/coach/turn` bodies.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionsRequest {
    pub model: String,
    pub input: Value,
    pub questions: Vec<DecisionQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecisionQuestion {
    Predicate {
        name: String,
        instructions: String,
    },
    Choice {
        name: String,
        instructions: String,
        choices: Vec<ChoiceOption>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionsResponse {
    pub model: String,
    pub answers: Vec<DecisionAnswer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecisionAnswer {
    Predicate {
        name: Option<String>,
        probability: f64,
    },
    Choice {
        name: Option<String>,
        choice: Value,
        confidence: f64,
    },
    Refusal {
        #[allow(dead_code)]
        name: Option<String>,
    },
}

impl DecisionsRequest {
    #[cfg(test)]
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decisions_request_serializes_model_and_questions() {
        let req = DecisionsRequest {
            model: "gpt-6-luna".into(),
            input: json!([{"role":"user","content":[{"type":"input_text","text":"hi"}]}]),
            questions: vec![
                DecisionQuestion::Predicate {
                    name: "worth_commenting".into(),
                    instructions: "peer comment?".into(),
                },
                DecisionQuestion::Predicate {
                    name: "worth_highlighting".into(),
                    instructions: "highlight?".into(),
                },
            ],
        };
        let Ok(json) = req.to_json() else {
            panic!("DecisionsRequest should serialize");
        };
        assert!(json.contains("gpt-6-luna"));
        assert!(json.contains("worth_highlighting"));
    }

    #[test]
    fn reply_mode_labels_and_help_differ() {
        use crate::prefs::CoachMode;
        assert_ne!(
            CoachMode::ExplainAsWeGo.label(),
            CoachMode::JustTheAnswer.label()
        );
        assert_ne!(
            CoachMode::ExplainAsWeGo.help(),
            CoachMode::JustTheAnswer.help()
        );
        assert!(CoachMode::ExplainAsWeGo.help().contains("unfamiliar"));
        assert!(CoachMode::JustTheAnswer.help().contains("brief"));
        assert_eq!(
            format!("{} {}", CoachMode::ExplainAsWeGo.help(), CoachMode::JustTheAnswer.help()),
            CoachMode::MODE_ROW_HELP
        );
    }
}
