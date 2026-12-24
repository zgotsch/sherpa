//! Client for the local Pi Durable sidecar (`harness/pi-durable`).
//!
//! Decisions arrive as a `gate` from Pi `models.classify` (not a raw OpenAI
//! Decisions HTTP shim). Commentary is optional JSON text from GenerationTask.

use crate::activity::judge::{self, ActivityJudge};
use crate::openai::SherpaReply;
use crate::openai::commentary::parse_sherpa_reply;
use crate::openai::decisions::SpeakDecision;
use crate::prefs::CoachMode;

use super::{DecideBrain, sidecar};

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

/// Pure JSON body for `POST /v1/coach/turn` (unit-tested; no network).
#[allow(clippy::too_many_arguments)] // mirrors the live POST field set 1:1
pub(crate) fn turn_body(
    image_data_url: &str,
    app_label: &str,
    window_title: Option<&str>,
    api_key: &str,
    force_speak: bool,
    user_question: Option<&str>,
    your_place: Option<&str>,
    coach_mode: CoachMode,
) -> serde_json::Value {
    serde_json::json!({
        "image_data_url": image_data_url,
        "app_label": app_label,
        "window_title": window_title,
        "openai_api_key": api_key,
        "force_speak": force_speak,
        "user_question": user_question,
        "your_place": your_place,
        "coach_mode": coach_mode.wire(),
    })
}

impl DecideBrain for PiDurableBrain {
    fn decide_and_maybe_comment(
        &self,
        image_data_url: &str,
        app_label: &str,
        window_title: Option<&str>,
        force_speak: bool,
        user_question: Option<&str>,
        your_place: Option<&str>,
    ) -> Result<(SpeakDecision, Option<SherpaReply>), String> {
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
        let body = turn_body(
            image_data_url,
            app_label,
            window_title,
            &self.api_key,
            force_speak,
            user_question,
            your_place,
            coach_mode,
        );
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
            .map(parse_sherpa_reply)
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

    fn judge_activity(
        &self,
        request: &crate::harness::JudgeRequest<'_>,
    ) -> Result<(ActivityJudge, Option<SherpaReply>), String> {
        sidecar::supervisor().ensure_running(Some(&self.api_key))?;
        let body = judge_body(request, &self.api_key);
        let url = format!("{}/v1/activity/judge", self.base_url);
        eprintln!(
            "sherpa: POST {url} app={:?} title={:?} presence={} batch={:?}",
            request.app_label, request.window_title, request.presence, request.batch_timeline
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
        let judge_json = value
            .get("judge")
            .ok_or_else(|| format!("pi-durable judge response missing judge: {value}"))?;
        let judged = judge::parse_judge_json(judge_json)?;
        eprintln!(
            "sherpa: judge activity={} stuck={} mistake={} speak={}",
            judged.activity, judged.stuck, judged.likely_mistake, judged.speak
        );
        let reply = if judged.speak {
            value
                .get("commentary")
                .and_then(|v| v.as_str())
                .map(parse_sherpa_reply)
        } else {
            None
        };
        Ok((judged, reply))
    }
}

/// Pure JSON body for `POST /v1/activity/judge` (unit-tested; no network).
pub(crate) fn judge_body(
    request: &crate::harness::JudgeRequest<'_>,
    api_key: &str,
) -> serde_json::Value {
    serde_json::json!({
        "image_data_url": request.image_data_url,
        "batch_timeline": request.batch_timeline,
        "recent_timeline": request.recent_timeline,
        "app_label": request.app_label,
        "window_title": request.window_title,
        "presence": request.presence,
        "your_place": request.your_place,
        "coach_mode": request.coach_mode.wire(),
        "openai_api_key": api_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_body_includes_coach_mode_both_values() {
        for mode in [CoachMode::ExplainAsWeGo, CoachMode::JustTheAnswer] {
            let body = turn_body(
                "data:image/png;base64,xx",
                "Zed",
                Some("main.rs"),
                "sk-test",
                false,
                None,
                Some("Day 7"),
                mode,
            );
            assert_eq!(
                body.get("coach_mode").and_then(|v| v.as_str()),
                Some(mode.wire()),
                "live POST body must carry coach_mode={}",
                mode.wire()
            );
            assert_eq!(body["app_label"], "Zed");
            assert_eq!(body["your_place"], "Day 7");
        }
    }

    #[test]
    fn judge_body_carries_batch_timeline_and_screenshot() {
        let timeline = vec!["del×1".into(), "undo×1".into()];
        let request = crate::harness::JudgeRequest {
            image_data_url: "data:image/png;base64,xx",
            batch_timeline: "app=dev.zed.Zed del×8 close=Stall",
            recent_timeline: &timeline,
            app_label: "Zed",
            window_title: Some("main.rs"),
            presence: "stall",
            your_place: Some("parser"),
            coach_mode: CoachMode::ExplainAsWeGo,
        };
        let body = judge_body(&request, "sk-test");
        assert_eq!(body["batch_timeline"], "app=dev.zed.Zed del×8 close=Stall");
        assert_eq!(body["presence"], "stall");
        assert_eq!(body["image_data_url"], "data:image/png;base64,xx");
        assert_eq!(body["recent_timeline"][0], "del×1");
    }

    #[test]
    fn judge_body_includes_coach_mode_both_values() {
        let timeline = vec!["del×1".into()];
        for mode in [CoachMode::ExplainAsWeGo, CoachMode::JustTheAnswer] {
            let request = crate::harness::JudgeRequest {
                image_data_url: "data:image/png;base64,xx",
                batch_timeline: "app=dev.zed.Zed del×8 close=Stall",
                recent_timeline: &timeline,
                app_label: "Zed",
                window_title: Some("main.rs"),
                presence: "stall",
                your_place: Some("parser"),
                coach_mode: mode,
            };
            let body = judge_body(&request, "sk-test");
            assert_eq!(
                body.get("coach_mode").and_then(|v| v.as_str()),
                Some(mode.wire()),
                "automatic judge POST body must carry coach_mode={}",
                mode.wire()
            );
        }
    }
}
