/**
 * Sherpa speak-gate via Pi's idiomatic classifier path (`models.classify`).
 *
 * OpenAI GPT-6 Luna is a `classifier` model; Pi maps bool→predicate / choice→choice
 * through the openai-decisions API. Same surface Codemode exposes as `models.classify()`.
 *
 * @see https://lucumr.pocoo.org/2026/10/6/codemode/
 * @see https://docs.pi.dev/latest/models (Use decision models)
 */

/** Classifier questions for one allowlisted editor screenshot. */
export function speakGateContext(appLabel, windowTitle, image) {
  const state = {
    app: appLabel,
    window_title: windowTitle ?? null,
    role: "pair_coach",
  };
  return {
    state,
    images: [image],
    questions: {
      worth_commenting: {
        type: "bool",
        instructions:
          "Sherpa is pairing as a calm coach. Is this a moment worth a short spoken comment (new file/focus, stuck on an error, exploring unfamiliar code)? Prefer silence during rapid typing or flow.",
        criteria: {
          true: "Worth a short spoken pair-coach comment",
          false: "Stay quiet; flow or nothing useful to say",
        },
      },
      worth_highlighting: {
        type: "bool",
        instructions:
          "Should the companion briefly highlight a region of this window (error text, suspicious diff hunk, confusing control flow)? Prefer no highlight during flow or when nothing specific stands out.",
        criteria: {
          true: "Highlight a specific on-screen region",
          false: "No highlight",
        },
      },
      situation: {
        type: "choice",
        instructions: "Classify the user's current coding situation.",
        criteria: {
          flow: "Rapid productive typing",
          exploring: "Reading / navigating unfamiliar code",
          stuck: "Blocked on an error or failed edit",
          focus_change: "Meaningful new file/tab/context",
        },
      },
    },
  };
}

/**
 * Map a ClassifierResult into the speak/skip gate Sherpa's Rune shell expects.
 * Thresholds match the former Direct `interpret_speak_gate`.
 */
export function gateFromClassify(result) {
  if (result.stopReason !== "stop") {
    return {
      speak: false,
      highlight: false,
      situation: "error",
      confidence: 0,
      reason: result.errorMessage || `classify ${result.stopReason}`,
    };
  }

  const answers = result.answers ?? {};
  const speakP =
    answers.worth_commenting?.type === "bool"
      ? answers.worth_commenting.probability
      : 0;
  const highlightP =
    answers.worth_highlighting?.type === "bool"
      ? answers.worth_highlighting.probability
      : 0;
  const situationAnswer = answers.situation;
  const situation =
    situationAnswer?.type === "choice" && typeof situationAnswer.choice === "string"
      ? situationAnswer.choice
      : "unknown";
  const situationConf =
    situationAnswer?.type === "choice" ? situationAnswer.confidence ?? 0 : 0;

  // Dogfood-friendly thresholds (SHE-20): still prefer silence on clear flow,
  // but speak sooner on exploring / stuck / focus_change so smoke isn't all Skip.
  const highlight = highlightP >= 0.55 && situation !== "flow";
  const speak = speakP >= 0.55 && situation !== "flow";
  const gate = {
    speak,
    highlight,
    situation,
    confidence: Math.max(situationConf, speakP),
    reason: speak
      ? null
      : `worth_commenting=${speakP.toFixed(2)} worth_highlighting=${highlightP.toFixed(2)} situation=${situation}`,
  };
  console.log(
    `sherpa-pi-durable: gateFromClassify speak=${speak} highlight=${highlight} ` +
      `situation=${situation} speakP=${speakP.toFixed(2)} highlightP=${highlightP.toFixed(2)}`,
  );
  return gate;
}

export function resolveLuna(models) {
  const model = models.getModelOfType("classifier", "openai", "gpt-6-luna");
  if (!model) {
    throw new Error(
      "openai/gpt-6-luna classifier missing from catalog (need @earendil-works/pi-ai openai provider)",
    );
  }
  return model;
}
