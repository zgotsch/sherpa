/**
 * Durable activity-judge task for Pi Durable.
 *
 * Classify infers activity + speak-up from batch, timeline, and screenshot.
 * Commentary runs only when the judge says speak.
 */
import { defineExtension, defineTask } from "@earendil-works/pi-durable";

import { resolveLuna } from "./classify.mjs";
import {
  activityJudgeContext,
  judgeFallbackReplyMode,
  judgeFromClassify,
  judgeGenerationPrompt,
} from "./judge.mjs";
import {
  assistantMessageText,
  parseDataUrl,
  runCommentaryResponses,
} from "./openai.mjs";

export const JudgeActivity = defineTask({
  name: "sherpa.judge-activity",
  version: 1,
  initial: () => ({ phase: "judge" }),
  phases: {
    judge: async (task, runtime, context) => {
      const {
        image_data_url,
        batch_timeline,
        recent_timeline,
        app_label,
        window_title,
        presence,
        your_place,
      } = task.input;
      const image = parseDataUrl(image_data_url);
      const luna = resolveLuna(runtime.models);
      const classifyContext = activityJudgeContext({
        batchTimeline: batch_timeline,
        recentTimeline: recent_timeline ?? [],
        image: { type: "image", mimeType: image.mimeType, data: image.data },
        appLabel: app_label ?? null,
        windowTitle: window_title ?? null,
        presence: presence ?? null,
        yourPlace: your_place ?? null,
      });

      const classify = await runtime.models.classify(luna, classifyContext, {
        ...(context.abortSignal === undefined
          ? {}
          : { signal: context.abortSignal }),
      });
      const judge = judgeFromClassify(classify);

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.judge.classify",
          data: {
            app: app_label ?? null,
            title: window_title ?? null,
            activity: judge.activity,
            stuck: judge.stuck,
            likely_mistake: judge.likely_mistake,
            speak: judge.speak,
            reason: judge.reason,
            stopReason: classify.stopReason,
          },
        });
        if (!judge.speak) {
          return {
            status: "terminal",
            outcome: {
              status: "completed",
              result: {
                judge,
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
            judge,
          },
        };
      }, context);
    },

    comment: async (task, runtime, context) => {
      const {
        image_data_url,
        app_label,
        openai_api_key,
        your_place,
        coach_mode,
      } = task.input;
      const { judge } = task.state.checkpoint;
      const replyMode = judgeFallbackReplyMode(coach_mode);

      let commentary = null;
      let commentarySource = "generation";
      try {
        commentary = await generateJudgeCommentary(
          runtime,
          context,
          image_data_url,
          app_label,
          judge,
          your_place ?? null,
          replyMode,
        );
      } catch (err) {
        console.warn(
          "sherpa-pi-durable: judge GenerationTask commentary failed, falling back to Responses:",
          err,
        );
        runtime.report(err);
        commentarySource = "responses_fallback";
        commentary = await runCommentaryResponses(
          openai_api_key,
          image_data_url,
          app_label,
          judge.activity,
          true,
          false,
          null,
          your_place ?? null,
          replyMode,
        );
      }

      await runtime.commit(async (tx) => {
        await tx.appendEntry(runtime.conversationId, {
          kind: "sherpa.judge.commentary",
          data: {
            app: app_label ?? null,
            activity: judge.activity,
            speak: judge.speak,
            source: commentarySource,
            commentary: commentary ? commentary.slice(0, 500) : null,
          },
        });
        return {
          status: "terminal",
          outcome: {
            status: "completed",
            result: {
              judge,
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

async function generateJudgeCommentary(
  runtime,
  context,
  imageDataUrl,
  appLabel,
  judge,
  yourPlace = null,
  replyMode = "explain_as_we_go",
) {
  const handle = await runtime.conversation(runtime.conversationId, context);
  if (!handle) throw new Error("judge conversation missing");

  const { mimeType, data } = parseDataUrl(imageDataUrl);
  const requestId = `sherpa-judge-comment-${runtime.taskId}-${runtime.now()}`;
  const submission = await handle.submit(
    {
      type: "input",
      requestId,
      content: [
        {
          type: "text",
          text: judgeGenerationPrompt({
            appLabel,
            judge,
            yourPlace,
            replyMode,
          }),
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

export const SherpaJudge = defineExtension({
  name: "sherpa-judge",
  namespace: {
    name: "sherpa_judge",
    description: "Sherpa activity judge",
  },
  tasks: [JudgeActivity],
});
