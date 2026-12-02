/**
 * Thin OpenAI Responses helper — GenerationTask fallback for commentary only.
 * Decisions go through Pi `models.classify` (see classify.mjs / codemode).
 */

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

function replyModeLine(mode) {
  if (mode === "just_the_answer") {
    return "Reply mode: Just the answer — terse. Stay quiet unless asked or clearly blocked.";
  }
  return "Reply mode: Explain as we go — on unfamiliar ground, explain context as you go. Stay quiet in flow.";
}

export function commentaryBody(
  imageDataUrl,
  appLabel,
  situation,
  wantComment,
  wantHighlight,
  userQuestion = null,
  yourPlace = null,
  replyMode = "explain_as_we_go",
) {
  const task =
    wantComment && wantHighlight
      ? "Write a short peer comment AND name the on-screen region that deserves a brief highlight."
      : wantComment
        ? "Write a short peer comment. Set attention to null."
        : wantHighlight
          ? "Set comment to an empty string and return only the on-screen region that should be highlighted."
          : 'Return {"comment":"","attention":null}.';
  const askLine = userQuestion
    ? ` User question (answer directly): ${userQuestion}`
    : "";
  const placeLine = yourPlace ? ` Your place: ${yourPlace}.` : "";
  const modeLine = replyModeLine(replyMode);
  return {
    model: "gpt-4.1-mini",
    store: false,
    input: [
      {
        role: "developer",
        content:
          `You are Sherpa, a principal engineer pairing as a peer. ${modeLine} 1–3 short sentences. Direct, useful, no shame, no style nits, no lectures. Notice intent and project shape. Do not mention that you are an AI or that you saw a screenshot.\n\nRespond with ONLY compact JSON (no markdown fences):\n{\"comment\":\"...\",\"attention\":null|{\"x\":0-1,\"y\":0-1,\"w\":0-1,\"h\":0-1},\"edit\":null|{\"file\":\"name.ext\",\"line\":N,\"rationale\":\"...\",\"scope\":\"edits line N only\",\"before\":\"...\",\"after\":\"...\"}}\nattention is a normalized rect in the screenshot (origin top-left) covering the thing you want highlighted, or null. Include edit only when you can quote the exact current line (before) and a precise single-line replacement (after) the person can Allow; otherwise edit is null.`,
      },
      {
        role: "user",
        content: [
          {
            type: "input_text",
            text: `App: ${appLabel}. Situation class: ${situation}.${placeLine}${askLine} ${task}`,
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

export async function runCommentaryResponses(
  apiKey,
  imageDataUrl,
  appLabel,
  situation,
  wantComment,
  wantHighlight,
  userQuestion = null,
  yourPlace = null,
  replyMode = "explain_as_we_go",
) {
  const gen = await openaiJson(
    apiKey,
    "/responses",
    commentaryBody(
      imageDataUrl,
      appLabel,
      situation,
      wantComment,
      wantHighlight,
      userQuestion,
      yourPlace,
      replyMode,
    ),
  );
  return extractOutputText(gen) || null;
}
