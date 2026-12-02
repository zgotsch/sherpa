# Coach decisions and Sherpa

The Pi Durable sidecar classifies each allowlisted screenshot (`models.classify`) into speak/skip, optionally generates commentary, and Sherpa's portrait card shows the comment, Skip reason, missing-key notice, or coach error.

## Sub-features

- `gate-from-classify` maps classifier answers to speak/highlight with 0.55 thresholds and flow→silence.
- `force-speak-override` remaps Skip/flow to Speak/`focus_change` with `forced: true`.
- `health` advertises `harness=pi-durable` for the Rust supervisor.
- `sherpa-skip-copy` refreshes Sherpa's card on Skip so silence is not a dead loop.
- `sidecar-spawn` auto-starts Node ≥22 on the configured port.

## How to get to it (user POV)

- Stay in an allowlisted editor until cadence fires (or press Comment now).
- Read Sherpa's card body under the status pill.

## Driving it with node test / cargo

Preconditions:

- `cd harness/pi-durable && npm ci` completed.
- For live turns: valid OpenAI key (not needed for pure contract tests).

- **Decision contract.** Run `cd harness/pi-durable && npm test`. All `gateFromClassify` and `applyForceSpeakOverride` cases pass.
- **Rust gate fixtures.** Run `cargo test` filters covering `SpeakDecision::from_gate_json` / decisions module.
- **Sidecar health (optional spawn).** `cargo test spawns_sidecar_and_answers_health` (uses port 18787).
- **Live.** One Comment now on Zed with key present → Sherpa non-placeholder text. Proof: Sherpa transcript file in evidence dir.

## Gotchas

- Full `/v1/coach/turn` against a live model is costed Tier C — contract tests stub classify.
- Default port 8787 collides with dogfood; always set `SHERPA_PI_DURABLE_PORT` / `DATA` under test mode.
- Speak (`say`) is explicitly de-scoped while TTS is reworked.
