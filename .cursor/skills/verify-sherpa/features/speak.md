# Speak (hold)

When a Speak comment appears, Sherpa currently shells out to macOS `say`. Pause stops in-flight speech. Zach is reworking speech (text side panel + voice input; TTS → v2), so verification only keeps existing empty/placeholder no-op coverage green.

## Sub-features

- `skip-placeholder` does not call `say` for empty / `(no comment text)`.
- `pause-stops` stops speech when Pause engages (live only until a Speaker seam exists).

## How to get to it (user POV)

- Receive a Speak comment with Pause off (automatic today).
- Press Pause during speech.

## Driving it with cargo

Preconditions:

- Do **not** add new `say` integration tests in this era.

- **CI floor.** `cargo test` in `speech` — empty/placeholder no-ops pass.
- **Live (deferred).** After TTS v2 lands, drive through an injected Speaker trait; assert stop-on-Pause without requiring audible hardware checks in CI.

## Gotchas

- `Speaker` is a process-global `OnceLock` with no fake seam today.
- Audible quality is Tier C / human only.
- Expanding speech tests beyond the CI floor is explicitly out of scope for the automated-testing push.
