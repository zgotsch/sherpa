/**
 * HTTP route helpers for the Pi Durable sidecar.
 *
 * Kept free of harness boot so Node tests can exercise the production
 * /health handler without opening SQLite or talking to OpenAI.
 */

export function healthPayload() {
  return {
    ok: true,
    harness: "pi-durable",
    brain: "sherpa.decide-turn",
    decisions: "models.classify",
    storage: "sqlite",
    extensions: ["codemode", "sherpa-decide", "sherpa-judge"],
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

/**
 * Production request handler used by `server.mjs`.
 *
 * @param {{
 *   handleTurn: (body: object) => Promise<object>,
 *   handleJudge?: (body: object) => Promise<object>,
 * }} deps
 */
export function createRequestHandler({ handleTurn, handleJudge }) {
  return async function handleRequest(req, res) {
    try {
      if (req.method === "GET" && req.url === "/health") {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify(healthPayload()));
        return;
      }
      if (req.method === "POST" && req.url === "/v1/coach/turn") {
        const body = await readJson(req);
        const out = await handleTurn(body);
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(JSON.stringify(out));
        return;
      }
      if (req.method === "POST" && req.url === "/v1/activity/judge") {
        if (typeof handleJudge !== "function") {
          res.writeHead(404, { "Content-Type": "application/json" });
          res.end(JSON.stringify({ error: "not found" }));
          return;
        }
        const body = await readJson(req);
        const out = await handleJudge(body);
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
  };
}
