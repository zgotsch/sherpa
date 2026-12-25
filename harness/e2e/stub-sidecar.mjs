#!/usr/bin/env node
/**
 * Deterministic Pi Durable stand-in for live-app E2E.
 * Stubs only the model/network boundary. Sherpa still POSTs the real
 * /v1/activity/judge and /v1/coach/turn contracts.
 */
import http from "node:http";
import fs from "node:fs";

const HOST = process.env.SHERPA_PI_DURABLE_HOST || "127.0.0.1";
const PORT = Number(process.env.SHERPA_PI_DURABLE_PORT || 18787);
const LOG = process.env.SHERPA_E2E_STUB_LOG || "";

function healthPayload() {
  return {
    ok: true,
    harness: "pi-durable",
    brain: "sherpa.decide-turn",
    decisions: "models.classify",
    storage: "sqlite",
    extensions: ["codemode", "sherpa-decide", "sherpa-judge"],
    stub: true,
  };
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

function record(entry) {
  if (!LOG) return;
  fs.appendFileSync(LOG, `${JSON.stringify({ t: Date.now(), ...entry })}\n`);
}

function judgeFor(body) {
  const timeline = String(body.batch_timeline || "");
  const title = String(body.window_title || "");
  const stuck =
    /error|failed|stall|panic/i.test(timeline) || /error|failed/i.test(title);
  return {
    judge: {
      activity: stuck ? "stalled" : "writing_code",
      stuck,
      likely_mistake: false,
      speak: stuck,
      reason: stuck ? "e2e stub stuck" : "e2e stub quiet",
    },
    commentary: stuck
      ? "The last edit still looks unfinished around that error."
      : null,
  };
}

const server = http.createServer(async (req, res) => {
  try {
    if (req.method === "GET" && req.url === "/health") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify(healthPayload()));
      return;
    }
    if (req.method === "POST" && req.url === "/v1/activity/judge") {
      const body = await readJson(req);
      record({
        path: "/v1/activity/judge",
        app_label: body.app_label || null,
        window_title: body.window_title || null,
        batch_timeline: body.batch_timeline || null,
        has_image: Boolean(body.image_data_url),
      });
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify(judgeFor(body)));
      return;
    }
    if (req.method === "POST" && req.url === "/v1/coach/turn") {
      const body = await readJson(req);
      record({
        path: "/v1/coach/turn",
        app_label: body.app_label || null,
        window_title: body.window_title || null,
        force_speak: Boolean(body.force_speak),
        user_question: body.user_question || null,
        has_image: Boolean(body.image_data_url),
      });
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          gate: {
            speak: true,
            highlight: false,
            situation: "asked",
            confidence: 0.99,
          },
          commentary: "E2E stub reply from Sherpa.",
        }),
      );
      return;
    }
    res.writeHead(404, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: "not found" }));
  } catch (err) {
    res.writeHead(500, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ error: String(err?.message || err) }));
  }
});

server.listen(PORT, HOST, () => {
  console.error(`sherpa-e2e-stub: http://${HOST}:${PORT}`);
});
