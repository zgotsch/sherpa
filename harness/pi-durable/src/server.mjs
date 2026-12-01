/**
 * Sherpa coach sidecar — Pi Durable harness around Decisions + commentary.
 *
 * Week-one shape: durable transcript + same OpenAI Decisions/Responses calls the
 * Rust Direct brain used. Next: fold Decisions into Durable tools/extensions.
 */
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { BACKGROUND_CONTEXT } from "@earendil-works/chord/context";
import { createModels } from "@earendil-works/pi-ai/models";
import { openaiProvider } from "@earendil-works/pi-ai/providers/openai";
import { createRegistry, Harness } from "@earendil-works/pi-durable";
import { openNodeSqliteStorage } from "@earendil-works/pi-durable/storage/sqlite/node";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const DATA = path.join(ROOT, "data");
const PORT = Number(process.env.SHERPA_PI_DURABLE_PORT || 8787);
const HOST = process.env.SHERPA_PI_DURABLE_HOST || "127.0.0.1";
const SQLITE = path.join(DATA, "sherpa-coach.sqlite");

fs.mkdirSync(DATA, { recursive: true });

const context = BACKGROUND_CONTEXT;
const models = createModels();
// Provider picks up OPENAI_API_KEY; per-request key also accepted from Sherpa.
models.setProvider(openaiProvider());

const registry = createRegistry();
const storage = await openNodeSqliteStorage(SQLITE);
const harness = await Harness.open(
  storage,
  {
    models,
    registry,
    identity: {
      attribution: {
        name: "sherpa",
        url: "https://github.com/zgotsch/sherpa",
      },
    },
  },
  context,
);
const root = await harness.root(context, {
  agent: {
    model: { provider: "openai", modelId: "gpt-4.1-mini" },
  },
});

console.log(`sherpa-pi-durable: harness open (sqlite ${SQLITE})`);

async function openaiJson(apiKey, pathname, body) {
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

function speakGateRequest(imageDataUrl, appLabel, windowTitle) {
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
          "A calm tech lead is pairing. Is this a moment worth a short spoken comment?",
      },
      {
        type: "predicate",
        name: "worth_highlighting",
        instructions:
          "Should the companion briefly highlight a region of this window?",
      },
      {
        type: "choice",
        name: "situation",
        instructions: "Classify the user's current coding situation.",
        choices: [
          { value: "flow", description: "Rapid productive typing" },
          { value: "exploring", description: "Reading / navigating unfamiliar code" },
          { value: "stuck", description: "Blocked on an error or failed edit" },
          { value: "focus_change", description: "Meaningful new file/tab/context" },
        ],
      },
    ],
  };
}

function commentaryRequest(imageDataUrl, appLabel, situation) {
  return {
    model: "gpt-4.1-mini",
    store: false,
    input: [
      {
        role: "developer",
        content:
          'You are a calm tech lead. Respond with ONLY JSON: {"comment":"...","attention":null|{"x":0-1,"y":0-1,"w":0-1,"h":0-1}}',
      },
      {
        role: "user",
        content: [
          {
            type: "input_text",
            text: `App: ${appLabel}. Situation: ${situation}. Write a short pair-coach comment.`,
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

function extractOutputText(value) {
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

function situationFromDecisions(decisions) {
  for (const a of decisions.answers ?? []) {
    if (a?.type === "choice" && a.name === "situation") {
      return typeof a.choice === "string" ? a.choice : JSON.stringify(a.choice);
    }
  }
  return "unknown";
}

function wantsSpeak(decisions) {
  let speakP = 0;
  let situation = "unknown";
  for (const a of decisions.answers ?? []) {
    if (a?.type === "predicate" && a.name === "worth_commenting") speakP = a.probability ?? 0;
    if (a?.type === "choice" && a.name === "situation") {
      situation = typeof a.choice === "string" ? a.choice : String(a.choice);
    }
  }
  return speakP >= 0.72 && situation !== "flow";
}

function wantsHighlight(decisions) {
  let highlightP = 0;
  let situation = "unknown";
  for (const a of decisions.answers ?? []) {
    if (a?.type === "predicate" && a.name === "worth_highlighting") {
      highlightP = a.probability ?? 0;
    }
    if (a?.type === "choice" && a.name === "situation") {
      situation = typeof a.choice === "string" ? a.choice : String(a.choice);
    }
  }
  return highlightP >= 0.68 && situation !== "flow";
}

/** Passive Durable write: bookkeeping only, no model generation. */
async function durableNote(data) {
  const submission = await root.submit(
    {
      type: "write",
      entry: {
        kind: "sherpa.coach.turn",
        data,
      },
    },
    context,
  );
  const settled = await submission.wait(context);
  if (settled.status !== "done") {
    throw new Error(
      `durable write unanswered: ${settled.reason || "unknown"}`,
    );
  }
  return settled.entry;
}

async function coachTurn(body) {
  const apiKey = body.openai_api_key || process.env.OPENAI_API_KEY;
  if (!apiKey) throw new Error("missing openai_api_key");
  const image = body.image_data_url;
  const app = body.app_label || "editor";
  const title = body.window_title || null;
  if (!image) throw new Error("missing image_data_url");

  const startedAt = Date.now();
  await durableNote({
    phase: "admit",
    app,
    title,
    started_at: startedAt,
    image_prefix: image.slice(0, 48),
  });

  const decisions = await openaiJson(
    apiKey,
    "/decisions",
    speakGateRequest(image, app, title),
  );

  let commentary = null;
  if (wantsSpeak(decisions) || wantsHighlight(decisions)) {
    const gen = await openaiJson(
      apiKey,
      "/responses",
      commentaryRequest(image, app, situationFromDecisions(decisions)),
    );
    commentary = extractOutputText(gen) || null;
  }

  await durableNote({
    phase: "settled",
    app,
    title,
    started_at: startedAt,
    situation: situationFromDecisions(decisions),
    speak: wantsSpeak(decisions),
    highlight: wantsHighlight(decisions),
    commentary: commentary ? commentary.slice(0, 500) : null,
  });

  return { decisions, commentary };
}

function readJson(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      try {
        resolve(JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}"));
      } catch (err) {
        reject(err);
      }
    });
    req.on("error", reject);
  });
}

const server = http.createServer(async (req, res) => {
  try {
    if (req.method === "GET" && req.url === "/health") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ ok: true, harness: "pi-durable" }));
      return;
    }
    if (req.method === "POST" && req.url === "/v1/coach/turn") {
      const body = await readJson(req);
      const out = await coachTurn(body);
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify(out));
      return;
    }
    res.writeHead(404, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: "not found" }));
  } catch (err) {
    console.error("sherpa-pi-durable:", err);
    res.writeHead(500, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: String(err?.message || err) }));
  }
});

server.listen(PORT, HOST, () => {
  console.log(`sherpa-pi-durable listening on http://${HOST}:${PORT}`);
});

async function shutdown() {
  console.log("sherpa-pi-durable: closing harness");
  server.close();
  await harness.close(context);
  process.exit(0);
}
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);
