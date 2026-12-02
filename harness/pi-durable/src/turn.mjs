/**
 * Production POST /v1/coach/turn handler body used by `server.mjs`.
 *
 * Harness I/O is injected so Node tests can exercise this same function without
 * booting Pi Durable / OpenAI — but must not reimplement the mode threading.
 */
import { normalizeReplyMode } from "./classify.mjs";
import { applyForceSpeakOverride } from "./force_speak.mjs";

/**
 * @param {{
 *   executeTurn: (input: object) => Promise<{ gate: object, commentary: string|null }>,
 *   runCommentary: (
 *     apiKey: string,
 *     image: string,
 *     app: string,
 *     situation: string,
 *     speak: boolean,
 *     highlight: boolean,
 *     userQuestion: string|null,
 *     yourPlace: string|null,
 *     replyMode: string,
 *   ) => Promise<string>,
 *   log?: (...args: unknown[]) => void,
 * }} deps
 */
export function createHandleTurn({ executeTurn, runCommentary, log = console.log }) {
  return async function handleTurn(body) {
    const apiKey = body.openai_api_key || process.env.OPENAI_API_KEY;
    if (!apiKey) throw new Error("missing openai_api_key");
    const image = body.image_data_url;
    const app = body.app_label || "editor";
    const title = body.window_title || null;
    const forceSpeak = Boolean(body.force_speak);
    const userQuestion =
      typeof body.user_question === "string" && body.user_question.trim()
        ? body.user_question.trim()
        : null;
    const yourPlace =
      typeof body.your_place === "string" && body.your_place.trim()
        ? body.your_place.trim()
        : null;
    const replyMode = normalizeReplyMode(body.coach_mode);
    if (!image) throw new Error("missing image_data_url");

    if (!process.env.OPENAI_API_KEY) {
      process.env.OPENAI_API_KEY = apiKey;
    }

    log(
      `sherpa-pi-durable: turn app=${app} title=${title ?? "-"} force_speak=${forceSpeak}` +
        ` ask=${userQuestion ? "yes" : "no"} place=${yourPlace ? "yes" : "no"} mode=${replyMode}`,
    );

    const input = {
      image_data_url: image,
      app_label: app,
      openai_api_key: apiKey,
      force_speak: forceSpeak,
      coach_mode: replyMode,
      ...(title ? { window_title: title } : {}),
      ...(userQuestion ? { user_question: userQuestion } : {}),
      ...(yourPlace ? { your_place: yourPlace } : {}),
    };

    let { gate, commentary } = await executeTurn(input);
    const before = gate;
    gate = applyForceSpeakOverride(gate, forceSpeak);
    if (forceSpeak && before && !before.speak && gate?.speak) {
      log(
        `sherpa-pi-durable: force_speak overriding Skip (${before.reason || before.situation})`,
      );
      if (!commentary) {
        commentary = await runCommentary(
          apiKey,
          image,
          app,
          gate.situation,
          true,
          Boolean(gate.highlight),
          userQuestion,
          yourPlace,
          replyMode,
        );
      }
    }
    log(
      `sherpa-pi-durable: result speak=${gate?.speak} situation=${gate?.situation} ` +
        `commentary=${commentary ? "yes" : "no"}`,
    );
    return { gate, commentary };
  };
}
