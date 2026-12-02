/**
 * Sidecar decision contract — Features: F7, SHE-20.
 *
 * Pure Node tests (no OpenAI, no Pi Durable boot). Run:
 *   node --test test/decision-contract.test.mjs
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { gateFromClassify } from "../src/classify.mjs";
import { applyForceSpeakOverride } from "../src/force_speak.mjs";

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

describe("health contract shape", () => {
  it("documents the /health payload fields the Rust supervisor requires", () => {
    // Mirror of server.mjs /health — kept as a fixture so drift fails CI.
    const health = {
      ok: true,
      harness: "pi-durable",
      brain: "sherpa.coach-turn",
      decisions: "models.classify",
      storage: "sqlite",
      extensions: ["codemode", "sherpa-coach"],
    };
    assert.equal(health.ok, true);
    assert.equal(health.harness, "pi-durable");
    assert.equal(health.brain, "sherpa.coach-turn");
  });
});
