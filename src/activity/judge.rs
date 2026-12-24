//! Activity judge types and recorded-classify parsing. No live API.

use serde_json::Value;

const SPEAK_THRESHOLD: f64 = 0.55;

const ACTIVITY_LABELS: &[&str] = &[
    "writing_code",
    "writing_prose",
    "reading",
    "debugging",
    "thrashing",
    "stalled",
    "idle",
    "afk",
];

/// Sidecar / recorded judgment for one mechanical batch.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityJudge {
    pub activity: String,
    pub stuck: bool,
    pub likely_mistake: bool,
    pub speak: bool,
    pub reason: String,
}

#[cfg(test)]
#[derive(Debug, serde::Deserialize)]
struct RecordedJudgeFile {
    #[serde(default)]
    classify: Option<Value>,
}

/// Parse a sidecar `judge` object or a recorded classify payload.
pub fn parse_judge_json(value: &Value) -> Result<ActivityJudge, String> {
    if value.get("activity").is_some() && value.get("speak").is_some() {
        return Ok(ActivityJudge {
            activity: value
                .get("activity")
                .and_then(|v| v.as_str())
                .unwrap_or("idle")
                .to_string(),
            stuck: value.get("stuck").and_then(|v| v.as_bool()).unwrap_or(false),
            likely_mistake: value
                .get("likely_mistake")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            speak: value.get("speak").and_then(|v| v.as_bool()).unwrap_or(false),
            reason: value
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        });
    }
    judge_from_classify(value)
}

#[cfg(test)]
pub fn parse_recorded(raw: &str) -> Result<ActivityJudge, String> {
    let file: RecordedJudgeFile = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let classify = file
        .classify
        .ok_or_else(|| "recorded judge missing classify".to_string())?;
    judge_from_classify(&classify)
}

/// Same thresholds as sidecar `judgeFromClassify`.
pub fn judge_from_classify(result: &Value) -> Result<ActivityJudge, String> {
    let stop = result
        .get("stopReason")
        .and_then(|v| v.as_str())
        .unwrap_or("missing");
    if stop != "stop" {
        let reason = result
            .get("errorMessage")
            .and_then(|v| v.as_str())
            .unwrap_or(stop)
            .to_string();
        return Ok(ActivityJudge {
            activity: "idle".into(),
            stuck: false,
            likely_mistake: false,
            speak: false,
            reason,
        });
    }
    let answers = result.get("answers").cloned().unwrap_or(Value::Null);
    let activity_raw = answers
        .get("activity")
        .and_then(|a| a.get("choice"))
        .and_then(|v| v.as_str())
        .unwrap_or("idle");
    let activity = if ACTIVITY_LABELS.contains(&activity_raw) {
        activity_raw.to_string()
    } else {
        "idle".into()
    };
    let stuck_p = bool_prob(answers.get("stuck"));
    let mistake_p = bool_prob(answers.get("likely_mistake"));
    let speak_p = bool_prob(answers.get("worth_speaking"));
    let stuck = stuck_p >= SPEAK_THRESHOLD;
    let likely_mistake = mistake_p >= SPEAK_THRESHOLD;
    let quiet_activity = matches!(activity.as_str(), "reading" | "idle" | "afk");
    let speak = speak_p >= SPEAK_THRESHOLD && (stuck || likely_mistake) && !quiet_activity;
    Ok(ActivityJudge {
        activity: activity.clone(),
        stuck,
        likely_mistake,
        speak,
        reason: if speak {
            String::new()
        } else {
            format!(
                "activity={activity} stuck={stuck_p:.2} likely_mistake={mistake_p:.2} worth_speaking={speak_p:.2}"
            )
        },
    })
}

fn bool_prob(answer: Option<&Value>) -> f64 {
    answer
        .and_then(|a| {
            if a.get("type").and_then(|v| v.as_str()) == Some("bool") {
                a.get("probability").and_then(|v| v.as_f64())
            } else {
                None
            }
        })
        .unwrap_or(0.0)
}

#[cfg(test)]
pub const STEADY_CODING_JUDGE: &str = include_str!("fixtures/steady-coding-quiet.judge.json");
#[cfg(test)]
pub const STEADY_CODING_MISTAKE_JUDGE: &str =
    include_str!("fixtures/steady-coding-mistake.judge.json");
#[cfg(test)]
pub const READING_JUDGE: &str = include_str!("fixtures/reading-quiet.judge.json");
#[cfg(test)]
pub const THRASHING_JUDGE: &str = include_str!("fixtures/thrashing-candidate.judge.json");
#[cfg(test)]
pub const STUCK_ERROR_JUDGE: &str = include_str!("fixtures/stuck-error-presence.judge.json");
#[cfg(test)]
pub const AFK_JUDGE: &str = include_str!("fixtures/afk-quiet.judge.json");
