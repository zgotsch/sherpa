# Ask Sherpa

Ask Sherpa replaces Comment now: it forces the next allowlisted decide turn to Speak (bypasses the 25s rate-limit wait and a Decisions Skip). It refuses while paused and opens Settings when no API key is present. Portrait opens a text panel (typed Send); tray queues immediately. TTS/`say` is deferred to v2 — assert Sherpa card text. The agent is only ever called **Sherpa** (never “the lead” / “Lead”).

## Sub-features

- `your-place-line` shows one quiet correctable goal line (empty fine). Inference from editor title when confident; otherwise a brief peer ask. Zach can also say “I’m working on …” via Ask. Not a task manager or task-shaped history.

- `ask-refuse-paused` shows Unpause copy and does not queue force-speak.
- `ask-missing-key` opens Settings without queueing.
- `ask-queue` sets `force_speak` for the decide loop (Send) and forwards typed text as `user_question`.
- `ask-requeue` re-arms force-speak after capture failure / leave-allowlist.
- `ask-bypass-cooldown` skips the decide-loop cooldown when force-speak is taken.
- `conversation-history` keeps plain ask/reply turns with optional editor context + attention — not a task list.
- `thinking-status` shows Thinking (not Sending) while an outbound turn runs.

## How to get to it (user POV)

- Click the portrait **Ask Sherpa** chip, then **Send**.
- Choose **Ask Sherpa** in the tray menu.

## Driving it with cargo / smoke-fake

Preconditions:

- Headless: none beyond a green build.
- Live Speak path: API key in test Keychain or `OPENAI_API_KEY`, allowlisted editor focused, Screen Recording granted for the binary under test.

- **UI gate.** Run `cargo test she20_comment_now_ui`. Expect RefusePaused / OpenSettingsMissingKey / QueueForceSpeak cases green.
- **Copy / history / place.** Run `cargo test thinking_label_replaces_sending conversation_history_keeps infer_place_from_file_title extract_working_on_statement ask_paused_copy`.
- **Requeue.** Run `cargo test she20_force_speak_take_and_requeue`.
- **Smoke rows.** `cargo run -- --smoke-fake` → PASS `comment_now_paused` / `comment_now_no_key`.
- **Live (Mac).** Unpaused + key present + Zed focused → **Ask Sherpa** → conversation history gains a note (or decide-path error); your-place line may fill from the window title. Paused → Sherpa card shows Unpause copy. Proof: screenshot + Sherpa card transcript. Do not assert `say`.

## Gotchas

- Tray and portrait must share `comment_now_ui_decision`; do not re-implement paused checks in only one path.
- Capture denial requeues force-speak; missing API key after cadence fires does **not** (Settings opens instead).
- Spoken audio is out of scope until TTS v2 — assert Sherpa card text, not `say`.
- Debug footer (API key source / allowlist dump / loop hints) must stay out of the portrait.
- Never name the agent “the lead” / “Lead” / “Ask the lead” in UI, strings, docs, or tests.
