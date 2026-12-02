//! Client for the local Pi Durable sidecar (`harness/pi-durable`).
//!
//! Decisions arrive as a `gate` from Pi `models.classify` (not a raw OpenAI
//! Decisions HTTP shim). Commentary is optional JSON text from GenerationTask.

use crate::openai::CoachReply;
use crate::openai::commentary::parse_coach_reply;
use crate::openai::decisions::SpeakDecision;

use super::{CoachBrain, sidecar};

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
        force_speak: bool,
        user_question: Option<&str>,
        your_place: Option<&str>,
    ) -> Result<(SpeakDecision, Option<CoachReply>), String> {
        sidecar::supervisor().ensure_running(Some(&self.api_key))?;

        // Health ping once per turn for dogfood logs (cheap local GET).
        let health_url = format!("{}/health", self.base_url);
        match ureq::get(&health_url).call() {
            Ok(mut resp) => {
                let body: serde_json::Value = resp.body_mut().read_json().unwrap_or_default();
                eprintln!("sherpa: sidecar /health ok force_speak={force_speak} body={body}");
            }
            Err(err) => eprintln!("sherpa: sidecar /health failed: {err}"),
        }

        let coach_mode = crate::prefs::current().coach_mode;
        let body = serde_json::json!({
            "image_data_url": image_data_url,
            "app_label": app_label,
            "window_title": window_title,
            "openai_api_key": self.api_key,
            "force_speak": force_speak,
            "user_question": user_question,
            "your_place": your_place,
            "coach_mode": coach_mode.wire(),
        });
        let url = format!("{}/v1/coach/turn", self.base_url);
        eprintln!(
            "sherpa: POST {url} app={app_label:?} title={window_title:?} force_speak={force_speak} \
             ask={user_question:?} place={your_place:?} mode={}",
            coach_mode.wire()
        );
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
        let value: serde_json::Value =
            response.body_mut().read_json().map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("pi-durable HTTP {status}: {value}"));
        }

        let gate = value
            .get("gate")
            .ok_or_else(|| format!("pi-durable response missing gate: {value}"))?;
        eprintln!("sherpa: classify gate={gate}");
        let decision = SpeakDecision::from_gate_json(gate)?;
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
        if decision.wants_comment() {
            let preview = reply
                .as_ref()
                .map(|r| r.comment.chars().take(80).collect::<String>())
                .unwrap_or_default();
            eprintln!("sherpa: commentary path ok preview={preview:?}");
        }
        Ok((decision, reply))
    }
}
