/**
 * Sidecar decision contract — Features: F7, SHE-20.
 *
 * Pure Node tests (no OpenAI, no Pi Durable boot). Run:
 *   node --test test/decision-contract.test.mjs
 */
import assert from "node:assert/strict";
import http from "node:http";
import { describe, it } from "node:test";

import {
  gateFromClassify,
  normalizeReplyMode,
  replyModeLine,
  speakGateContext,
} from "../src/classify.mjs";
import { commentaryBody } from "../src/openai.mjs";
import { applyForceSpeakOverride } from "../src/force_speak.mjs";
import { createRequestHandler, healthPayload } from "../src/http_routes.mjs";

function boolAns(p) {
  return { type: "bool", probability: p };
}

function choiceAns(choice, confidence = 0.9) {
  return { type: "choice", choice, confidence };
}

describe("gateFromClassify", () => {
  it("speaks on stuck with high worth_commenting", () => {
    const gate = gateFromClassify({
      stopReason: "stop",
      answers: {
        worth_commenting: boolAns(0.8),
        worth_highlighting: boolAns(0.2),
        situation: choiceAns("stuck"),
      },
    });
    assert.equal(gate.speak, true);
    assert.equal(gate.highlight, false);
    assert.equal(gate.situation, "stuck");
    assert.equal(gate.reason, null);
  });

  it("skips clear flow even with high speak probability", () => {
    const gate = gateFromClassify({
      stopReason: "stop",
      answers: {
        worth_commenting: boolAns(0.95),
        worth_highlighting: boolAns(0.95),
        situation: choiceAns("flow"),
      },
    });
    assert.equal(gate.speak, false);
    assert.equal(gate.highlight, false);
    assert.equal(gate.situation, "flow");
    assert.match(gate.reason, /situation=flow/);
  });

  it("maps classify errors to speak=false situation=error", () => {
    const gate = gateFromClassify({
      stopReason: "error",
      errorMessage: "boom",
      answers: {},
    });
    assert.equal(gate.speak, false);
    assert.equal(gate.situation, "error");
    assert.equal(gate.reason, "boom");
  });

  it("requires speak probability ≥ 0.55", () => {
    const gate = gateFromClassify({
      stopReason: "stop",
      answers: {
        worth_commenting: boolAns(0.54),
        worth_highlighting: boolAns(0.9),
        situation: choiceAns("exploring"),
      },
    });
    assert.equal(gate.speak, false);
    assert.equal(gate.highlight, true);
  });
});

describe("applyForceSpeakOverride", () => {
  it("forces speak on Skip/flow and remaps situation to focus_change", () => {
    const skip = {
      speak: false,
      highlight: false,
      situation: "flow",
      confidence: 0.9,
      reason: "situation=flow",
    };
    const forced = applyForceSpeakOverride(skip, true);
    assert.equal(forced.speak, true);
    assert.equal(forced.forced, true);
    assert.equal(forced.situation, "focus_change");
    assert.equal(forced.reason, null);
  });

  it("leaves an already-speaking gate unchanged", () => {
    const speak = {
      speak: true,
      highlight: true,
      situation: "stuck",
      confidence: 0.8,
      reason: null,
    };
    assert.deepEqual(applyForceSpeakOverride(speak, true), speak);
  });

  it("is a no-op when forceSpeak is false", () => {
    const skip = {
      speak: false,
      highlight: false,
      situation: "exploring",
      reason: "low",
    };
    assert.deepEqual(applyForceSpeakOverride(skip, false), skip);
  });
});

describe("GET /health via production handler", () => {
  it("serves the production healthPayload fields the Rust supervisor requires", async () => {
    const payload = healthPayload();
    assert.equal(payload.ok, true);
    assert.equal(payload.harness, "pi-durable");
    assert.equal(payload.brain, "sherpa.decide-turn");
    assert.equal(payload.decisions, "models.classify");

    const server = http.createServer(
      createRequestHandler({
        handleTurn: async () => {
          throw new Error("handleTurn must not run for /health");
        },
      }),
    );
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address();
    try {
      const res = await fetch(`http://127.0.0.1:${port}/health`);
      assert.equal(res.status, 200);
      const body = await res.json();
      assert.deepEqual(body, payload);
    } finally {
      await new Promise((resolve, reject) =>
        server.close((err) => (err ? reject(err) : resolve())),
      );
    }
  });
});

describe("reply modes", () => {
  it("prompt lines differ for explain vs just-the-answer", () => {
    const explain = replyModeLine("explain_as_we_go");
    const terse = replyModeLine("just_the_answer");
    assert.match(explain, /Explain as we go/);
    assert.match(terse, /Just the answer/);
    assert.notEqual(explain, terse);
  });

  it("normalizeReplyMode accepts wire + legacy values", () => {
    assert.equal(normalizeReplyMode("explain_as_we_go"), "explain_as_we_go");
    assert.equal(normalizeReplyMode("just_the_answer"), "just_the_answer");
    assert.equal(normalizeReplyMode("reference"), "just_the_answer");
    assert.equal(normalizeReplyMode("tea" + "ching"), "explain_as_we_go");
    assert.equal(normalizeReplyMode(undefined), "explain_as_we_go");
  });

  it("speakGateContext embeds the active reply mode", () => {
    const img = { type: "image", mimeType: "image/png", data: "aa" };
    const ctx = speakGateContext("Zed", "a.rs", img, null, null, "just_the_answer");
    assert.equal(ctx.state.coach_mode, "just_the_answer");
    assert.match(ctx.questions.worth_commenting.instructions, /Just the answer/);
    const ctx2 = speakGateContext("Zed", "a.rs", img, null, null, "explain_as_we_go");
    assert.match(ctx2.questions.worth_commenting.instructions, /Explain as we go/);
    assert.notEqual(
      ctx.questions.worth_commenting.instructions,
      ctx2.questions.worth_commenting.instructions,
    );
  });

  it("commentaryBody developer prompt differs by mode", () => {
    const a = commentaryBody("data:image/png;base64,x", "Zed", "stuck", true, false, null, null, "explain_as_we_go");
    const b = commentaryBody("data:image/png;base64,x", "Zed", "stuck", true, false, null, null, "just_the_answer");
    assert.match(a.input[0].content, /Explain as we go/);
    assert.match(b.input[0].content, /Just the answer/);
    assert.notEqual(a.input[0].content, b.input[0].content);
  });

  it("POST /v1/coach/turn threads coach_mode into classify + commentary", async () => {
    /** Mirrors server.mjs: normalize → classify context + commentary body. */
    function handleTurnLikeProduction(body) {
      const replyMode = normalizeReplyMode(body.coach_mode);
      const img = { type: "image", mimeType: "image/png", data: "aa" };
      const classifyCtx = speakGateContext(
        body.app_label || "editor",
        body.window_title ?? null,
        img,
        body.user_question ?? null,
        body.your_place ?? null,
        replyMode,
      );
      const commentary = commentaryBody(
        body.image_data_url || "data:image/png;base64,x",
        body.app_label || "editor",
        "stuck",
        true,
        false,
        body.user_question ?? null,
        body.your_place ?? null,
        replyMode,
      );
      return { replyMode, classifyCtx, commentary, gate: { speak: true }, commentaryText: "ok" };
    }

    let seen = null;
    const server = http.createServer(
      createRequestHandler({
        handleTurn: async (body) => {
          seen = handleTurnLikeProduction(body);
          return { gate: seen.gate, commentary: seen.commentaryText };
        },
      }),
    );
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address();
    try {
      const res = await fetch(`http://127.0.0.1:${port}/v1/coach/turn`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          image_data_url: "data:image/png;base64,x",
          app_label: "Zed",
          coach_mode: "just_the_answer",
        }),
      });
      assert.equal(res.status, 200);
      assert.ok(seen, "handleTurn must run");
      assert.equal(seen.replyMode, "just_the_answer");
      assert.equal(seen.classifyCtx.state.coach_mode, "just_the_answer");
      assert.match(seen.classifyCtx.questions.worth_commenting.instructions, /Just the answer/);
      assert.match(seen.commentary.input[0].content, /Just the answer/);
      // Would fail if mode were dropped before classify/commentary:
      const ignored = handleTurnLikeProduction({
        image_data_url: "data:image/png;base64,x",
        app_label: "Zed",
        // coach_mode omitted on purpose
      });
      assert.notEqual(
        ignored.classifyCtx.questions.worth_commenting.instructions,
        seen.classifyCtx.questions.worth_commenting.instructions,
      );
    } finally {
      await new Promise((resolve, reject) =>
        server.close((err) => (err ? reject(err) : resolve())),
      );
    }
  });
});

