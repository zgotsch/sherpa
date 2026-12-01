//! Client for the local Pi Durable sidecar (`harness/pi-durable`).
//!
//! Decisions arrive as a `gate` from Pi `models.classify` (not a raw OpenAI
//! Decisions HTTP shim). Commentary is optional JSON text from GenerationTask.

use crate::openai::commentary::parse_coach_reply;
use crate::openai::decisions::SpeakDecision;
use crate::openai::CoachReply;

use super::{sidecar, CoachBrain};

pub struct PiDurableBrain {
    base_url: String,
    /// Forwarded so the sidecar can call OpenAI without its own Keychain yet.
    api_key: String,
}

impl PiDurableBrain {
    pub fn from_env(api_key: String) -> Self {
        let base_url = sidecar::supervisor().base_url().to_string();
        Self { base_url, api_key }
    }
}

impl CoachBrain for PiDurableBrain {
    fn decide_and_maybe_comment(
        &self,
        image_data_url: &str,
        app_label: &str,
        window_title: Option<&str>,
    ) -> Result<(SpeakDecision, Option<CoachReply>), String> {
        sidecar::supervisor().ensure_running(Some(&self.api_key))?;

        let body = serde_json::json!({
            "image_data_url": image_data_url,
            "app_label": app_label,
            "window_title": window_title,
            "openai_api_key": self.api_key,
        });
        let url = format!("{}/v1/coach/turn", self.base_url);
        let mut response = ureq::post(&url)
            .header("Content-Type", "application/json")
            .send_json(&body)
            .map_err(|e| {
                format!(
                    "pi-durable sidecar unreachable at {url}: {e} \
                     (Sherpa auto-spawns it; need Node >=22 + harness/pi-durable)"
                )
            })?;
        let status = response.status();
        let value: serde_json::Value = response
            .body_mut()
            .read_json()
            .map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("pi-durable HTTP {status}: {value}"));
        }

        let gate = value
            .get("gate")
            .ok_or_else(|| format!("pi-durable response missing gate: {value}"))?;
        let decision = speak_decision_from_gate(gate)?;
        if !decision.wants_comment() && !decision.wants_highlight() {
            return Ok((decision, None));
        }
        let reply = value
            .get("commentary")
            .and_then(|v| v.as_str())
            .map(parse_coach_reply)
            .map(|mut r| {
                if !decision.wants_highlight() {
                    r.attention = None;
                }
                r
            });
        Ok((decision, reply))
    }
}

fn speak_decision_from_gate(gate: &serde_json::Value) -> Result<SpeakDecision, String> {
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
        Ok(SpeakDecision::Speak {
            situation,
            confidence,
            highlight,
        })
    } else {
        Ok(SpeakDecision::Skip {
            reason: gate
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("skip")
                .to_string(),
            highlight,
        })
    }
}
