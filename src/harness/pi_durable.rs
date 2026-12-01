//! Client for the local Pi Durable sidecar (`harness/pi-durable`).
//!
//! Package: `@earendil-works/pi-durable` (experimental durable agent harness).
//! Prefer SQLite-backed sessions in the sidecar for continuity across Sherpa restarts.

use crate::openai::commentary::parse_coach_reply;
use crate::openai::decisions::{SpeakDecision, interpret_speak_gate};
use crate::openai::types::DecisionsResponse;
use crate::openai::CoachReply;

use super::CoachBrain;

const DEFAULT_URL: &str = "http://127.0.0.1:8787";

pub struct PiDurableBrain {
    base_url: String,
    /// Forwarded so the sidecar can call OpenAI without its own Keychain yet.
    api_key: String,
}

impl PiDurableBrain {
    pub fn from_env(api_key: String) -> Self {
        let base_url = std::env::var("SHERPA_PI_DURABLE_URL")
            .unwrap_or_else(|_| DEFAULT_URL.into())
            .trim_end_matches('/')
            .to_string();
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
        let body = serde_json::json!({
            "image_data_url": image_data_url,
            "app_label": app_label,
            "window_title": window_title,
            // Sidecar should prefer its own secret store later; pass-through for week-one.
            "openai_api_key": self.api_key,
        });
        let url = format!("{}/v1/coach/turn", self.base_url);
        let mut response = ureq::post(&url)
            .header("Content-Type", "application/json")
            .send_json(&body)
            .map_err(|e| {
                format!(
                    "pi-durable sidecar unreachable at {url}: {e} \
                     (start with: cd harness/pi-durable && npm start)"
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

        let decisions: DecisionsResponse = serde_json::from_value(
            value
                .get("decisions")
                .cloned()
                .ok_or_else(|| format!("pi-durable response missing decisions: {value}"))?,
        )
        .map_err(|e| e.to_string())?;
        let decision = interpret_speak_gate(&decisions);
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
