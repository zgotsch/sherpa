/**
 * Sherpa coach extension for Pi Durable.
 *
 * - Tools `sherpa_decisions` / `sherpa_commentary` own the OpenAI call sites
 *   (callable by Durable tasks; also available to GenerationTask later).
 * - Task `sherpa.coach-turn` is the real coach path: durable Decisions phase,
 *   then commentary via GenerationTask (vision model) when speak/highlight wins.
 */
import { obj, str, bool, opt } from "@earendil-works/pi-schema";
import {
  defineExtension,
  defineTask,
  defineTool,
  section,
} from "@earendil-works/pi-durable";

import {
  assistantMessageText,
  interpretSpeakGate,
  parseDataUrl,
  runCommentaryResponses,
  runDecisions,
} from "./openai.mjs";

const DecisionsParams = obj({
  image_data_url: str(),
  app_label: str(),
  window_title: opt(str()),
  openai_api_key: str(),
});

const CommentaryParams = obj({
  image_data_url: str(),
  app_label: str(),
  situation: str(),
  want_comment: bool(),
  want_highlight: bool(),
  openai_api_key: str(),
  /** Prefer Durable GenerationTask; Responses is the crash-fallback. */
  via: opt(str()),
});

export const sherpaDecisions = defineTool({
  name: "sherpa_decisions",
  description:
    "Call OpenAI Decisions to gate speak/highlight for an allowlisted editor screenshot.",
  parameters: DecisionsParams,
  callers: ["tools", "model"],
  replay: "unsafe",
  async execute(args) {
    const decisions = await runDecisions(
      args.openai_api_key,
      args.image_data_url,
      args.app_label,
      args.window_title ?? null,
    );
    const gate = interpretSpeakGate(decisions);
    return {
      output: [
        {
          type: "text",
          text: `speak=${gate.speak} highlight=${gate.highlight} situation=${gate.situation}`,
        },
      ],
      structuredOutput: { decisions, gate },
      details: { decisions, gate },
    };
  },
});

export const sherpaCommentary = defineTool({
  name: "sherpa_commentary",
  description:
    "Generate short tech-lead commentary JSON for a screenshot after Decisions.",
  parameters: CommentaryParams,
  callers: ["tools", "model"],
  replay: "unsafe",
  async execute(args) {
    // Tool path uses Responses; CoachTurn prefers GenerationTask and only
    // falls back here if generation is unavailable.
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
 * Durable coach turn: Decisions → (optional) GenerationTask commentary.
 *
 * Result shape matches what the Rust PiDurableBrain expects over HTTP.
 */
export const CoachTurn = defineTask({
  name: "sherpa.coach-turn",
  version: 1,
  initial: () => ({ phase: "decide" }),
  phases: {
    decide: async (task, runtime, context) => {
      const {
        image_data_url,
        app_label,
        window_title,
        openai_api_key,
      } = task.input;

      const decisions = await runDecisions(
        openai_api_key,
        image_data_url,
        app_label,
        window_title ?? null,
      );
      const gate = interpretSpeakGate(decisions);

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.coach.decisions",
          data: {
            app: app_label,
            title: window_title ?? null,
            speak: gate.speak,
            highlight: gate.highlight,
            situation: gate.situation,
            reason: gate.reason,
          },
        });
        if (!gate.speak && !gate.highlight) {
          return {
            status: "terminal",
            outcome: {
              status: "completed",
              result: {
                decisions,
                commentary: null,
                gate,
              },
            },
          };
        }
        return {
          status: "running",
          checkpoint: {
            phase: "comment",
            decisions,
            gate,
          },
        };
      }, context);
    },

    comment: async (task, runtime, context) => {
      const { image_data_url, app_label, openai_api_key } = task.input;
      const { decisions, gate } = task.state.checkpoint;

      let commentary = null;
      let commentarySource = "generation";

      try {
        commentary = await generateCommentaryViaGeneration(
          runtime,
          context,
          image_data_url,
          app_label,
          gate,
        );
      } catch (err) {
        console.warn("sherpa-pi-durable: GenerationTask commentary failed, falling back to Responses:", err);
        runtime.report(err);
        commentarySource = "responses_fallback";
        commentary = await runCommentaryResponses(
          openai_api_key,
          image_data_url,
          app_label,
          gate.situation,
          gate.speak,
          gate.highlight,
        );
      }

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.coach.commentary",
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
              decisions,
              commentary,
              gate,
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
) {
  const handle = await runtime.conversation(runtime.conversationId, context);
  if (!handle) throw new Error("coach conversation missing");

  const { mimeType, data } = parseDataUrl(imageDataUrl);
  const wantComment = gate.speak;
  const wantHighlight = gate.highlight;
  const task =
    wantComment && wantHighlight
      ? "Write a short pair-coach comment AND name the on-screen region that deserves a brief highlight."
      : wantComment
        ? "Write a short pair-coach comment. Set attention to null."
        : wantHighlight
          ? "Do not lecture. Set comment to an empty string and return only the on-screen region that should be highlighted."
          : 'Return {"comment":"","attention":null}.';

  const requestId = `sherpa-comment-${runtime.taskId}-${runtime.now()}`;
  const submission = await handle.submit(
    {
      type: "input",
      requestId,
      content: [
        {
          type: "text",
          text: `App: ${appLabel}. Situation class: ${gate.situation}. ${task}`,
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

export const SherpaCoach = defineExtension({
  name: "sherpa-coach",
  sections: [
    section(
      "sherpa-preamble",
      () =>
        "You are Sherpa's calm tech-lead pair coach. When asked for commentary, respond with ONLY compact JSON: {\"comment\":\"...\",\"attention\":null|{\"x\":0-1,\"y\":0-1,\"w\":0-1,\"h\":0-1}}. No markdown fences. Do not mention screenshots or that you are an AI.",
      { tag: false },
    ),
  ],
  tools: [sherpaDecisions, sherpaCommentary],
  tasks: [CoachTurn],
});
