/**
 * Pure force-speak / Comment-now gate override (SHE-20).
 *
 * Shared by the HTTP sidecar path and DecideTurn so Node tests can lock the
 * speak/skip contract without booting Pi Durable or calling OpenAI.
 */

/**
 * @param {object|null|undefined} gate
 * @param {boolean} forceSpeak
 * @returns {object|null|undefined}
 */
export function applyForceSpeakOverride(gate, forceSpeak) {
  if (!forceSpeak || !gate || gate.speak) {
    return gate;
  }
  return {
    ...gate,
    speak: true,
    situation: gate.situation === "flow" ? "focus_change" : gate.situation,
    reason: null,
    forced: true,
  };
}
