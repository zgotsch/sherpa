/**
 * Sherpa coach sidecar — always Pi Durable.
 *
 * Decisions: `models.classify` (GPT-6 Luna / openai-decisions) inside durable
 * task `sherpa.coach-turn`. Codemode is installed so classify stays a harness
 * API (Armin) rather than a bespoke OpenAI HTTP shim.
 *
 * Storage: SQLite under ./data/sherpa-coach.sqlite
 */
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { BACKGROUND_CONTEXT } from "@earendil-works/chord/context";
import { createModels } from "@earendil-works/pi-ai/models";
import { openaiProvider } from "@earendil-works/pi-ai/providers/openai";
import { createRegistry, Harness } from "@earendil-works/pi-durable";
import { createCodemodeExtension } from "@earendil-works/pi-durable/codemode";
import { CodemodeSandbox } from "@earendil-works/pi-codemode";
import { openNodeSqliteStorage } from "@earendil-works/pi-durable/storage/sqlite/node";

import { CoachTurn, SherpaCoach } from "./coach-extension.mjs";
import { applyForceSpeakOverride } from "./force_speak.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const DATA = process.env.SHERPA_PI_DURABLE_DATA
  ? path.resolve(process.env.SHERPA_PI_DURABLE_DATA)
  : path.join(ROOT, "data");
const PORT = Number(process.env.SHERPA_PI_DURABLE_PORT || 8787);
const HOST = process.env.SHERPA_PI_DURABLE_HOST || "127.0.0.1";
const SQLITE = path.join(DATA, "sherpa-coach.sqlite");

fs.mkdirSync(DATA, { recursive: true });

const context = BACKGROUND_CONTEXT;
const models = createModels();
models.setProvider(openaiProvider());

const registry = createRegistry();
// Codemode exposes models.classify / generateImages on the harness side.
registry.install(
  createCodemodeExtension({
    sandbox: new CodemodeSandbox({ memoryLimitBytes: 256 * 1024 * 1024 }),
  }),
);
registry.install(SherpaCoach);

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
    // pi-durable `configure` maps extension lists via `.name` (string[] → undefined → Chord crash).
    extensions: [{ name: "codemode" }, { name: "sherpa-coach" }],
  },
});

console.log(`sherpa-pi-durable: harness open (sqlite ${SQLITE})`);

async function coachTurn(body) {
  const apiKey = body.openai_api_key || process.env.OPENAI_API_KEY;
  if (!apiKey) throw new Error("missing openai_api_key");
  const image = body.image_data_url;
  const app = body.app_label || "editor";
  const title = body.window_title || null;
  const forceSpeak = Boolean(body.force_speak);
  if (!image) throw new Error("missing image_data_url");

  if (!process.env.OPENAI_API_KEY) {
    process.env.OPENAI_API_KEY = apiKey;
  }

  console.log(
    `sherpa-pi-durable: coach/turn app=${app} title=${title ?? "-"} force_speak=${forceSpeak}`,
  );

  const input = {
    image_data_url: image,
    app_label: app,
    openai_api_key: apiKey,
    force_speak: forceSpeak,
    ...(title ? { window_title: title } : {}),
  };

  const taskId = await root.commit(
    (tx) =>
      tx.createTask(CoachTurn, input, {
        ownership: { kind: "conversation" },
      }),
    context,
  );

  const settled = await harness.waitForTask(taskId, context);
  const outcome = settled.state.outcome;
  if (!outcome || outcome.status !== "completed") {
    throw new Error(
      `coach-turn ${outcome?.status || "unknown"}: ${
        outcome?.error?.message || outcome?.reason || "no result"
      }`,
    );
  }

  let { gate, commentary } = outcome.result;
  const before = gate;
  gate = applyForceSpeakOverride(gate, forceSpeak);
  if (forceSpeak && before && !before.speak && gate?.speak) {
    console.log(
      `sherpa-pi-durable: force_speak overriding Skip (${before.reason || before.situation})`,
    );
    // Need commentary if classify skipped the comment phase.
    if (!commentary) {
      const { runCommentaryResponses } = await import("./openai.mjs");
      commentary = await runCommentaryResponses(
        apiKey,
        image,
        app,
        gate.situation,
        true,
        Boolean(gate.highlight),
      );
    }
  }
  console.log(
    `sherpa-pi-durable: result speak=${gate?.speak} situation=${gate?.situation} ` +
      `commentary=${commentary ? "yes" : "no"}`,
  );
  return { gate, commentary };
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
      res.end(
        JSON.stringify({
          ok: true,
          harness: "pi-durable",
          brain: "sherpa.coach-turn",
          decisions: "models.classify",
          storage: "sqlite",
          extensions: ["codemode", "sherpa-coach"],
        }),
      );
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
