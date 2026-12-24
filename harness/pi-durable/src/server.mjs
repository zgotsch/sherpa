/**
 * Sherpa decide-loop sidecar — always Pi Durable.
 *
 * Decisions: `models.classify` (GPT-6 Luna / openai-decisions) inside durable
 * task `sherpa.decide-turn`. Codemode is installed so classify stays a harness
 * API (Armin) rather than a bespoke OpenAI HTTP shim.
 *
 * Storage: SQLite under ./data/sherpa-decide.sqlite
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

import { DecideTurn, SherpaDecide } from "./coach-extension.mjs";
import { JudgeActivity, SherpaJudge } from "./judge-extension.mjs";
import { createHandleJudge } from "./judge_turn.mjs";
import { createRequestHandler } from "./http_routes.mjs";
import { createHandleTurn } from "./turn.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");
const DATA = process.env.SHERPA_PI_DURABLE_DATA
  ? path.resolve(process.env.SHERPA_PI_DURABLE_DATA)
  : path.join(ROOT, "data");
const PORT = Number(process.env.SHERPA_PI_DURABLE_PORT || 8787);
const HOST = process.env.SHERPA_PI_DURABLE_HOST || "127.0.0.1";
const SQLITE = path.join(DATA, "sherpa-decide.sqlite");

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
registry.install(SherpaDecide);
registry.install(SherpaJudge);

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
    extensions: [
      { name: "codemode" },
      { name: "sherpa-decide" },
      { name: "sherpa-judge" },
    ],
  },
});

console.log(`sherpa-pi-durable: harness open (sqlite ${SQLITE})`);

const handleTurn = createHandleTurn({
  async executeTurn(input) {
    const taskId = await root.commit(
      (tx) =>
        tx.createTask(DecideTurn, input, {
          ownership: { kind: "conversation" },
        }),
      context,
    );
    const settled = await harness.waitForTask(taskId, context);
    const outcome = settled.state.outcome;
    if (!outcome || outcome.status !== "completed") {
      throw new Error(
        `decide-turn ${outcome?.status || "unknown"}: ${
          outcome?.error?.message || outcome?.reason || "no result"
        }`,
      );
    }
    return outcome.result;
  },
  async runCommentary(...args) {
    const { runCommentaryResponses } = await import("./openai.mjs");
    return runCommentaryResponses(...args);
  },
});

const handleJudge = createHandleJudge({
  async executeJudge(input) {
    const taskId = await root.commit(
      (tx) =>
        tx.createTask(JudgeActivity, input, {
          ownership: { kind: "conversation" },
        }),
      context,
    );
    const settled = await harness.waitForTask(taskId, context);
    const outcome = settled.state.outcome;
    if (!outcome || outcome.status !== "completed") {
      throw new Error(
        `judge-activity ${outcome?.status || "unknown"}: ${
          outcome?.error?.message || outcome?.reason || "no result"
        }`,
      );
    }
    return outcome.result;
  },
});

const server = http.createServer(createRequestHandler({ handleTurn, handleJudge }));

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
