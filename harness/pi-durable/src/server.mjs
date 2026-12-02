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
import { createRequestHandler } from "./http_routes.mjs";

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
  const userQuestion =
    typeof body.user_question === "string" && body.user_question.trim()
      ? body.user_question.trim()
      : null;
  const yourPlace =
    typeof body.your_place === "string" && body.your_place.trim()
      ? body.your_place.trim()
      : null;
  const coachMode =
    body.coach_mode === "just_the_answer" || body.coach_mode === "explain_as_we_go"
      ? body.coach_mode
      : body.coach_mode === "reference"
        ? "just_the_answer"
        : body.coach_mode === "teaching"
          ? "explain_as_we_go"
          : "explain_as_we_go";
  if (!image) throw new Error("missing image_data_url");

  if (!process.env.OPENAI_API_KEY) {
    process.env.OPENAI_API_KEY = apiKey;
  }

  console.log(
    `sherpa-pi-durable: coach/turn app=${app} title=${title ?? "-"} force_speak=${forceSpeak}` +
      ` ask=${userQuestion ? "yes" : "no"} place=${yourPlace ? "yes" : "no"} mode=${coachMode}`,
  );

  const input = {
    image_data_url: image,
    app_label: app,
    openai_api_key: apiKey,
    force_speak: forceSpeak,
    coach_mode: coachMode,
    ...(title ? { window_title: title } : {}),
    ...(userQuestion ? { user_question: userQuestion } : {}),
    ...(yourPlace ? { your_place: yourPlace } : {}),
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
        userQuestion,
        yourPlace,
        coachMode,
      );
    }
  }
  console.log(
    `sherpa-pi-durable: result speak=${gate?.speak} situation=${gate?.situation} ` +
      `commentary=${commentary ? "yes" : "no"}`,
  );
  return { gate, commentary };
}

const server = http.createServer(createRequestHandler({ coachTurn }));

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
