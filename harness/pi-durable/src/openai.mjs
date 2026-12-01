/**
 * OpenAI Decisions + Responses helpers used by Sherpa Durable tools/tasks.
 * Matches the Rust Direct brain thresholds and request shapes.
 */

export function speakGateBody(imageDataUrl, appLabel, windowTitle) {
  const meta = windowTitle
    ? `Frontmost allowlisted app: ${appLabel}. Window: ${windowTitle}.`
    : `Frontmost allowlisted app: ${appLabel}.`;
  return {
    model: "gpt-6-luna",
    input: [
      {
        role: "user",
        content: [
          { type: "input_text", text: meta },
          {
            type: "input_image",
            image_url: imageDataUrl,
            detail: "low",
          },
        ],
      },
    ],
    questions: [
      {
        type: "predicate",
        name: "worth_commenting",
        instructions:
          "A calm tech lead is pairing. Is this a moment worth a short spoken comment (new file/focus, stuck on an error, exploring unfamiliar code)? Prefer silence during rapid typing or flow.",
      },
      {
        type: "predicate",
        name: "worth_highlighting",
        instructions:
          "Should the companion briefly highlight a region of this window (error text, suspicious diff hunk, confusing control flow) to draw the engineer's eye? Prefer no highlight during flow or when nothing specific stands out.",
      },
      {
        type: "choice",
        name: "situation",
        instructions: "Classify the user's current coding situation.",
        choices: [
          { value: "flow", description: "Rapid productive typing" },
          {
            value: "exploring",
            description: "Reading / navigating unfamiliar code",
          },
          { value: "stuck", description: "Blocked on an error or failed edit" },
          {
            value: "focus_change",
            description: "Meaningful new file/tab/context",
          },
        ],
      },
    ],
  };
}

export function commentaryBody(imageDataUrl, appLabel, situation, wantComment, wantHighlight) {
  const task =
    wantComment && wantHighlight
      ? "Write a short pair-coach comment AND name the on-screen region that deserves a brief highlight."
      : wantComment
        ? "Write a short pair-coach comment. Set attention to null."
        : wantHighlight
          ? 'Do not lecture. Set comment to an empty string and return only the on-screen region that should be highlighted.'
          : 'Return {"comment":"","attention":null}.';
  return {
    model: "gpt-4.1-mini",
    store: false,
    input: [
      {
        role: "developer",
        content:
          "You are a calm tech lead pairing with a strong engineer. Speak in 1–3 short sentences when commenting. No shame, no style nits, no lectures. Notice intent and project shape. Do not mention that you are an AI or that you saw a screenshot.\n\nRespond with ONLY compact JSON (no markdown fences):\n{\"comment\":\"...\",\"attention\":null|{\"x\":0-1,\"y\":0-1,\"w\":0-1,\"h\":0-1}}\nattention is a normalized rect in the screenshot (origin top-left) covering the thing you want highlighted, or null.",
      },
      {
        role: "user",
        content: [
          {
            type: "input_text",
            text: `App: ${appLabel}. Situation class: ${situation}. ${task}`,
          },
          {
            type: "input_image",
            image_url: imageDataUrl,
            detail: "low",
          },
        ],
      },
    ],
  };
}

export async function openaiJson(apiKey, pathname, body) {
  const res = await fetch(`https://api.openai.com/v1${pathname}`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${apiKey}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify(body),
  });
  const json = await res.json();
  if (!res.ok) {
    throw new Error(`OpenAI ${pathname} ${res.status}: ${JSON.stringify(json)}`);
  }
  return json;
}

export function situationFromDecisions(decisions) {
  for (const a of decisions.answers ?? []) {
    if (a?.type === "choice" && a.name === "situation") {
      return typeof a.choice === "string" ? a.choice : JSON.stringify(a.choice);
    }
  }
  return "unknown";
}

/** Same thresholds as Rust `interpret_speak_gate`. */
export function interpretSpeakGate(decisions) {
  let speakP = 0;
  let highlightP = 0;
  let situation = "unknown";
  let situationConf = 0;

  for (const a of decisions.answers ?? []) {
    if (a?.type === "predicate" && a.name === "worth_commenting") {
      speakP = a.probability ?? 0;
    } else if (a?.type === "predicate" && a.name === "worth_highlighting") {
      highlightP = a.probability ?? 0;
    } else if (a?.type === "choice" && a.name === "situation") {
      situation =
        typeof a.choice === "string" ? a.choice : String(a.choice ?? "unknown");
      situationConf = a.confidence ?? 0;
    } else if (a?.type === "refusal") {
      return {
        speak: false,
        highlight: false,
        situation: "refused",
        confidence: 0,
        reason: "decisions refused",
      };
    }
  }

  const highlight = highlightP >= 0.68 && situation !== "flow";
  const speak = speakP >= 0.72 && situation !== "flow";
  return {
    speak,
    highlight,
    situation,
    confidence: Math.max(situationConf, speakP),
    reason: speak
      ? null
      : `worth_commenting=${speakP.toFixed(2)} worth_highlighting=${highlightP.toFixed(2)} situation=${situation}`,
  };
}

export function extractOutputText(value) {
  if (typeof value?.output_text === "string" && value.output_text.trim()) {
    return value.output_text.trim();
  }
  const chunks = [];
  for (const item of value?.output ?? []) {
    if (item?.type !== "message") continue;
    for (const part of item.content ?? []) {
      if (part?.type === "output_text" && typeof part.text === "string") {
        chunks.push(part.text.trim());
      }
    }
  }
  return chunks.join("\n").trim();
}

export function parseDataUrl(dataUrl) {
  const m = /^data:([^;]+);base64,([\s\S]+)$/.exec(dataUrl);
  if (!m) throw new Error("image_data_url must be a data: URL");
  return { mimeType: m[1], data: m[2] };
}

export function assistantMessageText(entry) {
  const msg = entry?.model?.[0];
  if (!msg || msg.role !== "assistant") return null;
  const content = msg.content;
  if (typeof content === "string") return content.trim();
  if (!Array.isArray(content)) return null;
  const chunks = [];
  for (const part of content) {
    if (part?.type === "text" && typeof part.text === "string") {
      chunks.push(part.text.trim());
    }
  }
  const joined = chunks.join("\n").trim();
  return joined || null;
}

export async function runDecisions(apiKey, imageDataUrl, appLabel, windowTitle) {
  return openaiJson(
    apiKey,
    "/decisions",
    speakGateBody(imageDataUrl, appLabel, windowTitle),
  );
}

export async function runCommentaryResponses(
  apiKey,
  imageDataUrl,
  appLabel,
  situation,
  wantComment,
  wantHighlight,
) {
  const gen = await openaiJson(
    apiKey,
    "/responses",
    commentaryBody(imageDataUrl, appLabel, situation, wantComment, wantHighlight),
  );
  return extractOutputText(gen) || null;
}
