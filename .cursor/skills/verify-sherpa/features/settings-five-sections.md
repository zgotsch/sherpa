# Settings five sections

Settings is a dedicated window with five sections in order — **Coach**, **Apps**, **Access**, **Input**, **Window** — plus a one-line privacy statement. Always-on-top lives under Window (not on the portrait). Voice/push-to-talk controls are stubs until voice ships. The privacy gate reads the persisted Apps allowlist on every capture path.

## Sub-features

- Coach: Teaching / Reference dial; interrupt level Only when asked / Also when stuck / Also when I err (gates proactive cadence; Comment now always allowed)
- Apps: editable allowlist (defaults = six editors); Add frontmost app; Reset to six editors; persisted
- Access: API key status + Screen Recording / Microphone status with plain-language fix steps (mic not requested yet)
- Input: Voice + typing / Typing only + push-to-talk key stub copy
- Window: Always on top + corner position (persisted; applied via Rune `place`)
- Privacy statement replaces the old dogfood tip
- Stageshow mock: `stageshow/examples/sherpa-settings` (additive; does not overwrite `sherpa-demo`)

## How to get to it (user POV)

1. Launch Sherpa (`cargo run` or `open dist/Sherpa.app`).
2. Click portrait **Settings** (or tray → Settings).
3. Confirm section order Coach → Apps → Access → Input → Window and the privacy one-liner at the top.
4. Portrait chips show Pause / Comment now / Settings — no **On top** chip.

## Driving it with verify-sherpa

Headless / CI:

```bash
export SHERPA_TEST_MODE=1
export SHERPA_SETTINGS_PATH="${SHERPA_SETTINGS_PATH:-/tmp/sherpa-settings-verify-$$.json}"
cargo test prefs::
cargo test f5_
cargo test section_order_and_copy_contract
cargo run -- --smoke-fake
```

Expect:

- `prefs::tests::interrupt_level_gates_cadence_triggers` PASS
- `prefs::tests::defaults_include_six_editors_and_privacy_copy` PASS
- `prefs::tests::round_trip_settings_json` PASS
- `capture::allowlist::tests::add_and_remove_frontmost_style_entry` PASS
- smoke-fake still enforces F5 off-list / on-list capture

Live (Tier C): open Settings, toggle Teaching→Reference, change interrupt, Add frontmost, toggle Always on top, confirm portrait no longer has On top.

## Gotchas

- `SHERPA_SETTINGS_PATH` isolates prefs for parallel agents; without it, test mode writes a temp file under `/tmp`.
- Microphone status stays “not required yet” until voice input is built — do not treat that as a TCC failure.
- Portrait UX may also mock `sherpa-demo`; Settings mocks live in `sherpa-settings` to avoid collisions.
