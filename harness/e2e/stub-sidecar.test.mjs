import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const ROOT = path.dirname(fileURLToPath(import.meta.url));

function wait(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

test("stub sidecar health + judge stay deterministic and local", async () => {
  const port = 18000 + Math.floor(Math.random() * 1000);
  const log = path.join(os.tmpdir(), `sherpa-e2e-stub-${process.pid}.jsonl`);
  try {
    fs.unlinkSync(log);
  } catch {
    // fresh log
  }
  const child = spawn(process.execPath, [path.join(ROOT, "stub-sidecar.mjs")], {
    env: {
      ...process.env,
      SHERPA_PI_DURABLE_PORT: String(port),
      SHERPA_E2E_STUB_LOG: log,
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  try {
    let health;
    for (let i = 0; i < 40; i += 1) {
      try {
        const res = await fetch(`http://127.0.0.1:${port}/health`);
        health = await res.json();
        if (health?.ok) break;
      } catch {
        await wait(50);
      }
    }
    assert.equal(health?.ok, true);
    assert.equal(health?.harness, "pi-durable");
    assert.equal(health?.stub, true);

    const judge = await fetch(`http://127.0.0.1:${port}/v1/activity/judge`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        image_data_url: "data:image/png;base64,aaa",
        batch_timeline: "error title · stall",
        window_title: "error: build failed",
        openai_api_key: "e2e",
      }),
    });
    const body = await judge.json();
    assert.equal(body.judge.speak, true);
    assert.equal(body.judge.stuck, true);

    const lines = fs.readFileSync(log, "utf8").trim().split("\n");
    assert.equal(lines.length, 1);
    assert.match(lines[0], /\/v1\/activity\/judge/);
  } finally {
    child.kill("SIGTERM");
  }
});
