# Settings five sections

Settings is a dedicated window with five sections in order — **Coach**, **Apps**, **Access**, **Input**, **Window** — plus a one-line privacy statement. Always-on-top lives under Window (not on the portrait). Input shows a deferred typing-only note (no live Voice / PTT controls). The privacy gate reads the persisted Apps allowlist on every capture path.

## Sub-features

- Coach: Teaching / Reference dial; interrupt level Only when asked / Also when stuck / Also when I err (gates proactive cadence; Ask Sherpa / force-speak always allowed)
- Apps: editable allowlist (defaults = six editors); Add frontmost app; Reset to six editors; persisted
- Access: API key + Screen Recording with plain-language fix steps (no Microphone row until voice ships; no “preflight” jargon)
- Input: deferred copy only — typing in the portrait for now; voice later
- Window: Always on top + corner position (persisted; applied via Rune `place`)
- Privacy statement replaces the old dogfood tip
- Stageshow mock: `stageshow/examples/sherpa-settings` (additive; does not overwrite `sherpa-demo`)

## How to get to it (user POV)

1. Launch Sherpa (`cargo run` or `open dist/Sherpa.app`).
2. Click portrait **Settings** (or tray → Settings).
3. Confirm section order Coach → Apps → Access → Input → Window and the privacy one-liner at the top.
4. Portrait chips show Pause / Ask Sherpa (or Comment now until Portrait UX lands) / Settings — no **On top** chip.
5. Input has no Voice + typing / Typing only / PTT chips.

## Driving it with verify-sherpa

Headless / CI:

```bash
export SHERPA_TEST_MODE=1
export SHERPA_STATE_DB="${SHERPA_STATE_DB:-/tmp/sherpa-state-verify-$$.db}"
cargo test prefs::
cargo test store::
cargo test f5_
cargo test access_copy_is_plain
cargo test coach_loop_honors_interrupt
cargo run -- --smoke-fake
```

Expect:

- `prefs::tests::interrupt_level_gates_cadence_triggers` PASS
- `prefs::tests::state_db_path_policy_matches_store` PASS
- `prefs::tests::defaults_include_six_editors_and_privacy_copy` PASS
- `store::tests::round_trip_settings_allowlist_and_your_place` PASS
- `store::tests::imports_settings_json_then_retires_file` PASS
- `settings::tests::access_copy_is_plain_and_hides_deferred_voice` PASS (drives `apply_access_status` → `access_input_view_model`)
- `coach::tests::coach_loop_honors_interrupt_level_unless_force_speak` PASS (fake trigger + fake classifier via `continue_after_cadence_trigger`)
- `capture::allowlist::tests::add_and_remove_frontmost_style_entry` PASS
- smoke-fake still enforces F5 off-list / on-list capture

Live (Tier C): open Settings, toggle Teaching→Reference, change interrupt, Add frontmost, toggle Always on top, confirm portrait no longer has On top, confirm Input has no live voice chips.

## Gotchas

- `SHERPA_STATE_DB` applies **only** when `SHERPA_TEST_MODE` is on; without an explicit path, test mode opens a temp SQLite DB under `/tmp`.
- Microphone is hidden until voice ships — do not treat absence as a TCC failure.
- Portrait UX (#8) owns Ask Sherpa portrait/tray rename and `perm.hint()` plain steps; this feature owns Settings Access/Input + model peer prompts.
- Portrait UX may also mock `sherpa-demo`; Settings mocks live in `sherpa-settings` to avoid collisions.
