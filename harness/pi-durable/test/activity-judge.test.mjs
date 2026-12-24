/**
 * Activity judge contract — recorded classify only, no live API.
 */
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";

import {
  ACTIVITY_LABELS,
  activityJudgeContext,
  judgeFromClassify,
  judgeFromRecorded,
} from "../src/judge.mjs";
import { createHandleJudge } from "../src/judge_turn.mjs";
import { createRequestHandler } from "../src/http_routes.mjs";
import { replyModeLine } from "../src/classify.mjs";
import {
  judgeFallbackReplyMode,
  judgeGenerationPrompt,
} from "../src/judge.mjs";

const FIXTURES = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures");

function loadRecorded(name) {
  return JSON.parse(fs.readFileSync(path.join(FIXTURES, `${name}.judge.json`), "utf8"));
}

describe("activityJudgeContext", () => {
  it("embeds batch, timeline, and screenshot without per-keystroke text", () => {
    const img = { type: "image", mimeType: "image/png", data: "aa" };
    const ctx = activityJudgeContext({
      batchTimeline: "app=dev.zed.Zed del×8 close=Stall",
      recentTimeline: ["key×1", "del×1", "batch app=dev.zed.Zed del×8 close=Stall"],
      image: img,
      appLabel: "Zed",
      windowTitle: "main.rs",
      presence: "stall",
      yourPlace: "parser",
    });
    assert.equal(ctx.state.batch, "app=dev.zed.Zed del×8 close=Stall");
    assert.equal(ctx.state.recent_timeline.length, 3);
    assert.equal(ctx.images.length, 1);
    assert.equal(ctx.questions.activity.type, "choice");
    for (const label of ACTIVITY_LABELS) {
      assert.ok(ctx.questions.activity.criteria[label], label);
    }
    assert.match(ctx.questions.stuck.instructions, /thrashing/);
    assert.match(ctx.questions.worth_speaking.instructions, /steady typing/);
    const prompt = JSON.stringify(ctx);
    const banned = new RegExp(
      "\\b(" + ["coa", "tea", "tut"].map((p, i) => p + ["ch\\w*", "ch\\w*", "or\\w*"][i]).join("|") + ")\\b",
      "i",
    );
    assert.doesNotMatch(prompt, banned);
  });

  it("omits the screenshot when none is provided", () => {
    const ctx = activityJudgeContext({
      batchTimeline: "app=dev.zed.Zed scroll×3 close=Max",
    });
    assert.equal(ctx.images.length, 0);
  });
});

describe("judgeFromClassify recorded traces", () => {
  it("keeps steady coding quiet", () => {
    const judge = judgeFromRecorded(loadRecorded("steady-coding-quiet"));
    assert.equal(judge.activity, "writing_code");
    assert.equal(judge.stuck, false);
    assert.equal(judge.speak, false);
  });

  it("keeps reading quiet", () => {
    const judge = judgeFromRecorded(loadRecorded("reading-quiet"));
    assert.equal(judge.activity, "reading");
    assert.equal(judge.speak, false);
  });

  it("speaks on recorded thrashing", () => {
    const judge = judgeFromRecorded(loadRecorded("thrashing-candidate"));
    assert.equal(judge.activity, "thrashing");
    assert.equal(judge.stuck, true);
    assert.equal(judge.likely_mistake, false);
    assert.equal(judge.speak, true);
  });

  it("speaks on recorded stuck/error with likely mistake", () => {
    const judge = judgeFromRecorded(loadRecorded("stuck-error-presence"));
    assert.equal(judge.activity, "debugging");
    assert.equal(judge.stuck, true);
    assert.equal(judge.likely_mistake, true);
    assert.equal(judge.speak, true);
  });

  it("keeps AFK quiet", () => {
    const judge = judgeFromRecorded(loadRecorded("afk-quiet"));
    assert.equal(judge.activity, "afk");
    assert.equal(judge.speak, false);
  });

  it("maps classify errors to speak=false", () => {
    const judge = judgeFromClassify({
      stopReason: "error",
      errorMessage: "boom",
      answers: {},
    });
    assert.equal(judge.speak, false);
    assert.equal(judge.reason, "boom");
  });
});

describe("POST /v1/activity/judge", () => {
  it("requires a screenshot and batch, then returns the recorded judge", async () => {
    const recorded = loadRecorded("thrashing-candidate");
    let seen = null;
    const handleJudge = createHandleJudge({
      log() {},
      async executeJudge(input) {
        seen = input;
        return { judge: judgeFromRecorded(recorded), commentary: null };
      },
    });
    const server = http.createServer(
      createRequestHandler({
        handleTurn: async () => {
          throw new Error("handleTurn must not run for judge");
        },
        handleJudge,
      }),
    );
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address();
    try {
      const missing = await fetch(`http://127.0.0.1:${port}/v1/activity/judge`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          openai_api_key: "sk-test",
          batch_timeline: "app=dev.zed.Zed del×8 close=Stall",
        }),
      });
      assert.equal(missing.status, 500);

      const res = await fetch(`http://127.0.0.1:${port}/v1/activity/judge`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          image_data_url: "data:image/png;base64,x",
          openai_api_key: "sk-test",
          batch_timeline: "app=dev.zed.Zed del×8 close=Stall",
          recent_timeline: ["del×1", "undo×1"],
          app_label: "Zed",
          window_title: "main.rs",
          presence: "stall",
        }),
      });
      const text = await res.text();
      assert.equal(res.status, 200, text);
      const body = JSON.parse(text);
      assert.equal(body.judge.activity, "thrashing");
      assert.equal(body.judge.speak, true);
      assert.ok(seen, "executeJudge must run");
      assert.equal(seen.batch_timeline, "app=dev.zed.Zed del×8 close=Stall");
      assert.deepEqual(seen.recent_timeline, ["del×1", "undo×1"]);
    } finally {
      await new Promise((resolve, reject) =>
        server.close((err) => (err ? reject(err) : resolve())),
      );
    }
  });

  it("threads just_the_answer into the judge task input", async () => {
    let seen = null;
    const handleJudge = createHandleJudge({
      log() {},
      async executeJudge(input) {
        seen = input;
        return {
          judge: judgeFromRecorded(loadRecorded("thrashing-candidate")),
          commentary: "terse",
        };
      },
    });
    await handleJudge({
      image_data_url: "data:image/png;base64,x",
      openai_api_key: "sk-test",
      batch_timeline: "app=dev.zed.Zed del×8 close=Stall",
      app_label: "Zed",
      coach_mode: "just_the_answer",
    });
    assert.equal(seen?.coach_mode, "just_the_answer");
  });
});

describe("automatic judge reply mode", () => {
  const judge = {
    activity: "thrashing",
    stuck: true,
    likely_mistake: false,
    speak: true,
  };

  it("puts just_the_answer on the generation prompt", () => {
    const prompt = judgeGenerationPrompt({
      appLabel: "Zed",
      judge,
      yourPlace: "parser",
      replyMode: "just_the_answer",
    });
    assert.match(prompt, /Just the answer/);
    assert.equal(prompt.includes(replyModeLine("just_the_answer")), true);
    assert.doesNotMatch(prompt, /Explain as we go/);
  });

  it("puts just_the_answer on the Responses fallback", () => {
    assert.equal(judgeFallbackReplyMode("just_the_answer"), "just_the_answer");
    assert.equal(judgeFallbackReplyMode("reference"), "just_the_answer");
    assert.notEqual(judgeFallbackReplyMode("just_the_answer"), "explain_as_we_go");
  });
});
