/**
 * Production POST /v1/activity/judge handler body used by `server.mjs`.
 *
 * Screenshot is required: capture happens only when a batch is judged.
 * Tests inject executeJudge / runCommentary and never call a live API.
 */
import { normalizeReplyMode } from "./classify.mjs";
import { judgeFromClassify } from "./judge.mjs";

/**
 * @param {{
 *   executeJudge: (input: object) => Promise<{ judge: object, commentary: string|null }>,
 *   runCommentary?: (...args: unknown[]) => Promise<string>,
 *   log?: (...args: unknown[]) => void,
 * }} deps
 */
export function createHandleJudge({ executeJudge, log = console.log }) {
  return async function handleJudge(body) {
    const apiKey = body.openai_api_key || process.env.OPENAI_API_KEY;
    if (!apiKey) throw new Error("missing openai_api_key");
    const image = body.image_data_url;
    if (!image) throw new Error("missing image_data_url");
    const batch =
      typeof body.batch_timeline === "string" ? body.batch_timeline.trim() : "";
    if (!batch) throw new Error("missing batch_timeline");
    const recent = Array.isArray(body.recent_timeline)
      ? body.recent_timeline.filter((line) => typeof line === "string")
      : [];
    const app = body.app_label || "editor";
    const title = body.window_title || null;
    const presence = body.presence || null;
    const yourPlace =
      typeof body.your_place === "string" && body.your_place.trim()
        ? body.your_place.trim()
        : null;
    const replyMode = normalizeReplyMode(body.coach_mode);

    if (!process.env.OPENAI_API_KEY) {
      process.env.OPENAI_API_KEY = apiKey;
    }

    log(
      `sherpa-pi-durable: judge app=${app} title=${title ?? "-"} presence=${presence ?? "-"}`,
    );

    const input = {
      image_data_url: image,
      batch_timeline: batch,
      recent_timeline: recent,
      app_label: app,
      openai_api_key: apiKey,
      ...(title ? { window_title: title } : {}),
      ...(presence ? { presence } : {}),
      ...(yourPlace ? { your_place: yourPlace } : {}),
      coach_mode: replyMode,
    };

    const out = await executeJudge(input);
    const judge = out?.judge ?? judgeFromClassify(out?.classify);
    log(
      `sherpa-pi-durable: judge activity=${judge?.activity} stuck=${judge?.stuck} ` +
        `speak=${judge?.speak} commentary=${out?.commentary ? "yes" : "no"}`,
    );
    return { judge, commentary: out?.commentary ?? null };
  };
}
