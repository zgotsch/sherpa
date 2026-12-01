//! Speak/skip gate types. Live gating is sidecar `models.classify` (`gateFromClassify`).
//!
//! Features: F7 (tech-lead comment), F9 (attention when highlight), F11 (pause —
//! consume this gate only when outbound I/O is allowed).

#[derive(Debug, Clone, PartialEq)]
pub enum SpeakDecision {
    Speak {
        situation: String,
        confidence: f64,
        /// Decisions also wants a transient on-screen highlight.
        highlight: bool,
    },
    Skip {
        reason: String,
        /// Highlight can fire even when we stay silent.
        highlight: bool,
    },
}

impl SpeakDecision {
    pub fn wants_highlight(&self) -> bool {
        match self {
            Self::Speak { highlight, .. } | Self::Skip { highlight, .. } => *highlight,
        }
    }

    pub fn wants_comment(&self) -> bool {
        matches!(self, Self::Speak { .. })
    }

    /// Parse sidecar `gate` JSON from `models.classify` / `gateFromClassify`.
    pub fn from_gate_json(gate: &serde_json::Value) -> Result<Self, String> {
        let speak = gate
            .get("speak")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| format!("gate.speak missing: {gate}"))?;
        let highlight = gate
            .get("highlight")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let situation = gate
            .get("situation")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let confidence = gate
            .get("confidence")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if speak {
            Ok(Self::Speak {
                situation,
                confidence,
                highlight,
            })
        } else {
            Ok(Self::Skip {
                reason: gate
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("skip")
                    .to_string(),
                highlight,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openai::types::{DecisionAnswer, DecisionsRequest, DecisionsResponse};

    /// Threshold reference matching sidecar `gateFromClassify`.
    fn interpret_speak_gate(response: &DecisionsResponse) -> SpeakDecision {
        let mut speak_p = 0.0;
        let mut highlight_p = 0.0;
        let mut situation = "unknown".to_string();
        let mut situation_conf = 0.0;

        for answer in &response.answers {
            match answer {
                DecisionAnswer::Predicate { name, probability } => match name.as_deref() {
                    Some("worth_commenting") => speak_p = *probability,
                    Some("worth_highlighting") => highlight_p = *probability,
                    _ => {}
                },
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
                        highlight: false,
                    };
                }
            }
        }

        // Keep in sync with harness/pi-durable/src/classify.mjs gateFromClassify.
        let highlight = highlight_p >= 0.55 && situation != "flow";
        if speak_p >= 0.55 && situation != "flow" {
            SpeakDecision::Speak {
                situation,
                confidence: situation_conf.max(speak_p),
                highlight,
            }
        } else {
            SpeakDecision::Skip {
                reason: format!(
                    "worth_commenting={speak_p:.2} worth_highlighting={highlight_p:.2} \
                     situation={situation}"
                ),
                highlight,
            }
        }
    }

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
        assert!(json.contains("worth_highlighting"));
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
                DecisionAnswer::Predicate {
                    name: Some("worth_highlighting".into()),
                    probability: 0.1,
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
            SpeakDecision::Skip {
                highlight: false,
                ..
            }
        ));
    }

    #[test]
    fn interpret_skips_flow_even_when_predicate_high() {
        let response = DecisionsResponse {
            model: "gpt-6-luna".into(),
            answers: vec![
                DecisionAnswer::Predicate {
                    name: Some("worth_commenting".into()),
                    probability: 0.9,
                },
                DecisionAnswer::Predicate {
                    name: Some("worth_highlighting".into()),
                    probability: 0.9,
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
            SpeakDecision::Skip {
                highlight: false,
                ..
            }
        ));
    }

    #[test]
    fn interpret_can_highlight_without_speaking() {
        let response = DecisionsResponse {
            model: "gpt-6-luna".into(),
            answers: vec![
                DecisionAnswer::Predicate {
                    name: Some("worth_commenting".into()),
                    probability: 0.3,
                },
                DecisionAnswer::Predicate {
                    name: Some("worth_highlighting".into()),
                    probability: 0.85,
                },
                DecisionAnswer::Choice {
                    name: Some("situation".into()),
                    choice: serde_json::json!("stuck"),
                    confidence: 0.8,
                },
            ],
        };
        match interpret_speak_gate(&response) {
            SpeakDecision::Skip { highlight: true, .. } => {}
            other => panic!("expected silent highlight, got {other:?}"),
        }
    }

    #[test]
    fn f7_gate_json_speak_and_skip_round_trip() {
        let speak = SpeakDecision::from_gate_json(&serde_json::json!({
            "speak": true,
            "highlight": true,
            "situation": "stuck",
            "confidence": 0.91
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(speak.wants_comment());
        assert!(speak.wants_highlight());

        let skip = SpeakDecision::from_gate_json(&serde_json::json!({
            "speak": false,
            "highlight": false,
            "reason": "flow",
            "situation": "flow"
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(!skip.wants_comment());
        assert!(!skip.wants_highlight());
    }
}
