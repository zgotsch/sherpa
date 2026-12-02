# Comment now

Comment now forces the next allowlisted decide turn to Speak: it bypasses the 25s rate-limit wait and overrides a Decisions Skip on the sidecar. It refuses while paused and opens Settings when no API key is present.

## Sub-features

- `comment-refuse-paused` shows Unpause copy and does not queue force-speak.
- `comment-missing-key` opens Settings without queueing.
- `comment-queue` sets `force_speak` for the decide loop.
- `comment-requeue` re-arms force-speak after capture failure / leave-allowlist.
- `comment-bypass-cooldown` skips the decide-loop cooldown when force-speak is taken.

## How to get to it (user POV)

- Click the portrait **Comment now** chip.
- Choose **Comment now** in the tray menu.

## Driving it with cargo / smoke-fake

Preconditions:

- Headless: none beyond a green build.
- Live Speak path: API key in test Keychain or `OPENAI_API_KEY`, allowlisted editor focused, Screen Recording granted for the binary under test.

- **UI gate.** Run `cargo test she20_comment_now_ui`. Expect RefusePaused / OpenSettingsMissingKey / QueueForceSpeak cases green.
- **Requeue.** Run `cargo test she20_force_speak_take_and_requeue`.
- **Smoke rows.** `cargo run -- --smoke-fake` → PASS `comment_now_paused`, `comment_now_no_key`.
- **Live (Mac).** Unpaused + key present + Zed focused → **Comment now** → Sherpa card shows a comment (or decide-path error). Paused → Sherpa card shows Unpause copy. Proof: screenshot + Sherpa card text transcript.

## Gotchas

- Tray and portrait must share the same UI decision helper; do not re-implement paused checks in only one path.
- Capture denial requeues force-speak; missing API key after cadence fires does **not** (Settings opens instead).
- Spoken audio is out of scope until TTS v2 — assert Sherpa card text, not `say`.
