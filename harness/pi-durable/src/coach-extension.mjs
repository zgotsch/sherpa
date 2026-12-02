/**
 * Sherpa coach extension for Pi Durable.
 *
 * Decisions: `runtime.models.classify()` (Pi classifier / OpenAI Decisions via
 * openai-decisions) — the same API Codemode exposes as `models.classify()`.
 * Commentary: GenerationTask when speak/highlight wins (Responses fallback).
 *
 * Codemode is installed on the harness so classify/image APIs stay on the
 * harness side (Armin: not regular tools).
 */
import { obj, str, bool, opt } from "@earendil-works/pi-schema";
import {
  defineExtension,
  defineTask,
  defineTool,
  section,
} from "@earendil-works/pi-durable";

import {
  gateFromClassify,
  replyModeLine,
  resolveLuna,
  speakGateContext,
} from "./classify.mjs";
import { applyForceSpeakOverride } from "./force_speak.mjs";
import {
  assistantMessageText,
  parseDataUrl,
  runCommentaryResponses,
} from "./openai.mjs";

const CommentaryParams = obj({
  image_data_url: str(),
  app_label: str(),
  situation: str(),
  want_comment: bool(),
  want_highlight: bool(),
  openai_api_key: str(),
});

/** Fallback commentary tool (Responses). Prefer GenerationTask in DecideTurn. */
export const sherpaCommentary = defineTool({
  name: "sherpa_commentary",
  description:
    "Generate short Sherpa peer commentary JSON for a screenshot after classify.",
  parameters: CommentaryParams,
  callers: ["tools", "model"],
  replay: "unsafe",
  async execute(args) {
    const commentary = await runCommentaryResponses(
      args.openai_api_key,
      args.image_data_url,
      args.app_label,
      args.situation,
      args.want_comment,
      args.want_highlight,
    );
    return {
      output: [{ type: "text", text: commentary ?? "" }],
      structuredOutput: { commentary },
      details: { commentary },
    };
  },
});

/**
 * Durable coach turn: models.classify (Decisions) → optional GenerationTask.
 */
export const DecideTurn = defineTask({
  name: "sherpa.decide-turn",
  version: 2,
  initial: () => ({ phase: "decide" }),
  phases: {
    decide: async (task, runtime, context) => {
      const {
        image_data_url,
        app_label,
        window_title,
        force_speak,
        user_question,
        your_place,
        coach_mode,
      } = task.input;
      const image = parseDataUrl(image_data_url);
      const luna = resolveLuna(runtime.models);
      const classifyContext = speakGateContext(
        app_label,
        window_title ?? null,
        { type: "image", mimeType: image.mimeType, data: image.data },
        user_question ?? null,
        your_place ?? null,
        coach_mode ?? "explain_as_we_go",
      );

      // Idiomatic Pi Decisions path (same as Codemode `models.classify`).
      const classify = await runtime.models.classify(luna, classifyContext, {
        ...(context.abortSignal === undefined
          ? {}
          : { signal: context.abortSignal }),
      });
      let gate = gateFromClassify(classify);
      const before = gate;
      gate = applyForceSpeakOverride(gate, force_speak);
      if (force_speak && before && !before.speak && gate?.speak) {
        console.log(
          `sherpa-pi-durable: force_speak in task overriding Skip (${before.reason || before.situation})`,
        );
      }

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.decide.classify",
          data: {
            app: app_label,
            title: window_title ?? null,
            model: `${classify.provider}/${classify.model}`,
            stopReason: classify.stopReason,
            speak: gate.speak,
            highlight: gate.highlight,
            situation: gate.situation,
            reason: gate.reason,
            forced: Boolean(gate.forced),
          },
        });
        if (!gate.speak && !gate.highlight) {
          return {
            status: "terminal",
            outcome: {
              status: "completed",
              result: {
                gate,
                commentary: null,
                classify_stop: classify.stopReason,
              },
            },
          };
        }
        return {
          status: "running",
          checkpoint: {
            phase: "comment",
            gate,
          },
        };
      }, context);
    },

    comment: async (task, runtime, context) => {
      const {
        image_data_url,
        app_label,
        openai_api_key,
        user_question,
        your_place,
        coach_mode,
      } = task.input;
      const { gate } = task.state.checkpoint;

      let commentary = null;
      let commentarySource = "generation";

      try {
        commentary = await generateCommentaryViaGeneration(
          runtime,
          context,
          image_data_url,
          app_label,
          gate,
          user_question ?? null,
          your_place ?? null,
          coach_mode ?? "explain_as_we_go",
        );
      } catch (err) {
        console.warn(
          "sherpa-pi-durable: GenerationTask commentary failed, falling back to Responses:",
          err,
        );
        runtime.report(err);
        commentarySource = "responses_fallback";
        commentary = await runCommentaryResponses(
          openai_api_key,
          image_data_url,
          app_label,
          gate.situation,
          gate.speak,
          gate.highlight,
          user_question ?? null,
          your_place ?? null,
          coach_mode ?? "explain_as_we_go",
        );
      }

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.decide.commentary",
          data: {
            app: app_label,
            situation: gate.situation,
            speak: gate.speak,
            highlight: gate.highlight,
            source: commentarySource,
            commentary: commentary ? commentary.slice(0, 500) : null,
          },
        });
        return {
          status: "terminal",
          outcome: {
            status: "completed",
            result: {
              gate,
              commentary,
              commentary_source: commentarySource,
            },
          },
        };
      }, context);
    },
  },
  abort: async (_task, runtime, context) => {
    await runtime.commit(
      () => ({ status: "terminal", outcome: { status: "aborted" } }),
      context,
    );
  },
});

async function generateCommentaryViaGeneration(
  runtime,
  context,
  imageDataUrl,
  appLabel,
  gate,
  userQuestion = null,
  yourPlace = null,
  replyMode = "explain_as_we_go",
) {
  const handle = await runtime.conversation(runtime.conversationId, context);
  if (!handle) throw new Error("coach conversation missing");

  const { mimeType, data } = parseDataUrl(imageDataUrl);
  const wantComment = gate.speak;
  const wantHighlight = gate.highlight;
  const taskText =
    wantComment && wantHighlight
      ? "Write a short peer comment AND name the on-screen region that deserves a brief highlight."
      : wantComment
        ? "Write a short peer comment. Set attention to null."
        : wantHighlight
          ? "Set comment to an empty string and return only the on-screen region that should be highlighted."
          : 'Return {"comment":"","attention":null}.';
  const askLine = userQuestion
    ? ` User question (answer directly): ${userQuestion}`
    : "";
  const placeLine = yourPlace ? ` Your place: ${yourPlace}.` : "";
  const modeLine = replyModeLine(replyMode);

  const requestId = `sherpa-comment-${runtime.taskId}-${runtime.now()}`;
  const submission = await handle.submit(
    {
      type: "input",
      requestId,
      content: [
        {
          type: "text",
          text: `App: ${appLabel}. Situation class: ${gate.situation}. ${modeLine}.${placeLine}${askLine} ${taskText}`,
        },
        { type: "image", mimeType, data },
      ],
    },
    context,
  );
  const settled = await submission.wait(context);
  if (settled.status !== "done" || settled.type !== "input") {
    throw new Error(
      `GenerationTask unanswered: ${settled.reason || settled.status}`,
    );
  }
  const entry = await runtime.entry(settled.answer, context);
  const text = assistantMessageText(entry);
  if (!text) throw new Error("GenerationTask produced empty commentary");
  return text;
}

export const SherpaDecide = defineExtension({
  name: "sherpa-decide",
  namespace: {
    name: "sherpa",
    description: "Sherpa peer helpers",
  },
  sections: [
    section(
      "sherpa-preamble",
      () =>
        "You are Sherpa, a principal engineer pairing as a peer. When asked for commentary, respond with ONLY compact JSON: {\"comment\":\"...\",\"attention\":null|{\"x\":0-1,\"y\":0-1,\"w\":0-1,\"h\":0-1},\"edit\":null|{\"file\":\"name.ext\",\"line\":N,\"rationale\":\"...\",\"scope\":\"edits line N only\",\"before\":\"...\",\"after\":\"...\"}}. No markdown fences. Direct, useful takes — match the active reply mode. Do not mention screenshots or that you are an AI. Include edit only when you can quote the exact current line (before) and a precise single-line replacement (after); otherwise edit is null. Prefer Codemode `models.classify` for decision/classifier work — do not invent bespoke HTTP Decisions clients.",
      { tag: false },
    ),
  ],
  tools: [sherpaCommentary],
  tasks: [DecideTurn],
});
