//! Request/response shapes for `POST /v1/decisions` (image-capable control plane).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Build a Decisions request that asks whether the companion should speak, plus a
/// coarse situation class. Images ride as `input_image` data URLs.
#[derive(Debug, Clone, Serialize)]
pub struct DecisionsRequest {
    pub model: String,
    pub input: Value,
    pub questions: Vec<DecisionQuestion>,
}

#[derive(Debug, Clone, Serialize)]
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

#[derive(Debug, Clone, Serialize)]
pub struct ChoiceOption {
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DecisionsResponse {
    #[allow(dead_code)]
    pub model: String,
    pub answers: Vec<DecisionAnswer>,
}

#[derive(Debug, Clone, Deserialize)]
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
    /// Scaffold helper: one image + speak? predicate + situation choice.
    pub fn speak_gate(image_data_url: &str, app_label: &str, window_title: Option<&str>) -> Self {
        let meta = match window_title {
            Some(title) => format!("Frontmost allowlisted app: {app_label}. Window: {title}."),
            None => format!("Frontmost allowlisted app: {app_label}."),
        };
        let mode = crate::prefs::coach_mode();
        let mode_line = match mode {
            crate::prefs::CoachMode::Teaching => {
                "Mode: Teaching — more why when it matters; stay quiet in flow. Peer tone only — never invent a hint to tutor."
            }
            crate::prefs::CoachMode::Reference => {
                "Mode: Reference — short pointers when asked or clearly blocked; quieter otherwise. Peer tone only."
            }
        };
        let place = crate::prefs::your_place();
        let place_line = if place.is_empty() {
            "Your place: (unset — infer from the screen when confident; never block).".to_string()
        } else {
            format!("Your place: {place}")
        };
        let meta = format!("{meta} {mode_line} {place_line}");
        Self {
            // Decisions-dedicated model per current OpenAI docs.
            model: "gpt-6-luna".into(),
            input: json!([
                {
                    "role": "user",
                    "content": [
                        { "type": "input_text", "text": meta },
                        {
                            "type": "input_image",
                            "image_url": image_data_url,
                            "detail": "low"
                        }
                    ]
                }
            ]),
            questions: vec![
                DecisionQuestion::Predicate {
                    name: "worth_commenting".into(),
                    instructions: "Sherpa is a principal engineer pairing as a peer. Is this \
                        worth a short comment (focus change, error, unfamiliar code) — or stay \
                        silent in flow? Never invent a hint for the sake of teaching."
                        .into(),
                },
                DecisionQuestion::Predicate {
                    name: "worth_highlighting".into(),
                    instructions: "Should Sherpa briefly highlight a region of this window \
                        (error text, suspicious diff hunk, confusing control flow)? Prefer no \
                        highlight during flow or when nothing specific stands out. No tutoring."
                        .into(),
                },
                DecisionQuestion::Choice {
                    name: "situation".into(),
                    instructions: "Classify the user's current coding situation.".into(),
                    choices: vec![
                        ChoiceOption {
                            value: "flow".into(),
                            description: Some("Rapid productive typing".into()),
                        },
                        ChoiceOption {
                            value: "exploring".into(),
                            description: Some("Reading / navigating unfamiliar code".into()),
                        },
                        ChoiceOption {
                            value: "stuck".into(),
                            description: Some("Blocked on an error or failed edit".into()),
                        },
                        ChoiceOption {
                            value: "focus_change".into(),
                            description: Some("Meaningful new file/tab/context".into()),
                        },
                    ],
                },
            ],
        }
    }

    #[cfg(test)]
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_json_round_trips_model_name() {
        let req = DecisionsRequest::speak_gate("data:image/png;base64,x", "Zed", None);
        let Ok(json) = req.to_json() else {
            panic!("speak-gate JSON should serialize");
        };
        assert!(json.contains("gpt-6-luna"));
        assert!(json.contains("worth_highlighting"));
    }
}
