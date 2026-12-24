/**
 * Sidecar activity judge: infer what the person is doing and whether to speak.
 *
 * Input is a compact mechanical batch, a recent bounded timeline, and a
 * screenshot captured only when that batch is judged. Tests feed recorded
 * classify results — no live API.
 */
import { normalizeReplyMode, replyModeLine } from "./classify.mjs";

export const ACTIVITY_LABELS = [
  "writing_code",
  "writing_prose",
  "reading",
  "debugging",
  "thrashing",
  "stalled",
  "idle",
  "afk",
];

const SPEAK_THRESHOLD = 0.55;

/** Classifier questions for one judged activity batch. */
export function activityJudgeContext({
  batchTimeline,
  recentTimeline = [],
  image = null,
  appLabel = null,
  windowTitle = null,
  presence = null,
  yourPlace = null,
} = {}) {
  const timeline = Array.isArray(recentTimeline)
    ? recentTimeline.filter((line) => typeof line === "string" && line.trim())
    : [];
  const state = {
    role: "sherpa_peer",
    batch: batchTimeline ?? "",
    recent_timeline: timeline,
    app: appLabel ?? null,
    window_title: windowTitle ?? null,
    presence: presence ?? null,
    your_place: yourPlace ?? null,
  };
  const images = image ? [image] : [];
  return {
    state,
    images,
    questions: {
      activity: {
        type: "choice",
        instructions:
          "Infer the person's current activity from the compact batch, the recent bounded timeline, and the screenshot. Pick the closest label. writing_code is steady implementation. writing_prose is drafting sentences. reading is scrolling or scanning without editing. debugging is investigating a failure. thrashing is repeated undo/delete without progress. stalled is a pause after a problem. idle is present but not working. afk is gone.",
        criteria: {
          writing_code: "Steady implementation in the editor",
          writing_prose: "Drafting sentences or comments as prose",
          reading: "Scrolling or scanning without editing",
          debugging: "Investigating a failure or diagnostic",
          thrashing: "Repeated undo or delete without progress",
          stalled: "Paused after a problem, still present",
          idle: "Present but not working",
          afk: "Away; no recent input",
        },
      },
      stuck: {
        type: "bool",
        instructions:
          "Is the person stuck? True for thrashing, a stall after a problem, or a lasting error. False for steady typing, quiet reading, or AFK.",
        criteria: {
          true: "Stuck: thrashing, stall after a problem, or lasting error",
          false: "Not stuck",
        },
      },
      likely_mistake: {
        type: "bool",
        instructions:
          "Do the recent edits look like a likely mistake — a wrong change, a broken edit, or an undo loop after a bad change? False when the edits look intentional.",
        criteria: {
          true: "Likely mistake in the recent edits",
          false: "Edits look intentional",
        },
      },
      worth_speaking: {
        type: "bool",
        instructions:
          "Should Sherpa speak up now? Stay quiet for steady typing, quiet reading, and AFK. Speak only if the person is stuck or a likely mistake is visible.",
        criteria: {
          true: "Worth a short peer comment",
          false: "Stay quiet",
        },
      },
    },
  };
}

function boolProb(answer) {
  return answer?.type === "bool" && typeof answer.probability === "number"
    ? answer.probability
    : 0;
}

function choiceLabel(answer) {
  return answer?.type === "choice" && typeof answer.choice === "string"
    ? answer.choice
    : "idle";
}

/**
 * Map a recorded or live classify result into the activity judge Sherpa expects.
 */
export function judgeFromClassify(result) {
  if (!result || result.stopReason !== "stop") {
    return {
      activity: "idle",
      stuck: false,
      likely_mistake: false,
      speak: false,
      confidence: 0,
      reason: result?.errorMessage || `classify ${result?.stopReason || "missing"}`,
    };
  }

  const answers = result.answers ?? {};
  const activity = choiceLabel(answers.activity);
  const activityConf =
    answers.activity?.type === "choice" ? answers.activity.confidence ?? 0 : 0;
  const stuckP = boolProb(answers.stuck);
  const mistakeP = boolProb(answers.likely_mistake);
  const speakP = boolProb(answers.worth_speaking);
  const stuck = stuckP >= SPEAK_THRESHOLD;
  const likelyMistake = mistakeP >= SPEAK_THRESHOLD;
  const quietActivity =
    activity === "reading" || activity === "idle" || activity === "afk";
  const speak =
    speakP >= SPEAK_THRESHOLD && (stuck || likelyMistake) && !quietActivity;

  return {
    activity: ACTIVITY_LABELS.includes(activity) ? activity : "idle",
    stuck,
    likely_mistake: likelyMistake,
    speak,
    confidence: Math.max(activityConf, speakP, stuckP),
    reason: speak
      ? null
      : `activity=${activity} stuck=${stuckP.toFixed(2)} likely_mistake=${mistakeP.toFixed(2)} worth_speaking=${speakP.toFixed(2)}`,
  };
}

/** Replay a recorded classify payload through the same parser live turns use. */
export function judgeFromRecorded(recorded) {
  return judgeFromClassify(recorded?.classify ?? recorded);
}

/** GenerationTask prompt for an automatic speak-up, including Replies mode. */
export function judgeGenerationPrompt({
  appLabel,
  judge,
  yourPlace = null,
  replyMode: rawReplyMode,
} = {}) {
  const replyMode = normalizeReplyMode(rawReplyMode);
  const placeLine = yourPlace ? ` Your place: ${yourPlace}.` : "";
  const modeLine = replyModeLine(replyMode);
  return (
    `App: ${appLabel}. Activity: ${judge.activity}. Stuck: ${judge.stuck}. ` +
    `Likely mistake: ${judge.likely_mistake}.${placeLine} ${modeLine}. ` +
    "Write a short peer comment. Set attention to null."
  );
}

/** Reply mode passed to the Responses commentary fallback. */
export function judgeFallbackReplyMode(replyMode) {
  return normalizeReplyMode(replyMode);
}
