# Settings five sections

Settings is a dedicated sidebar window with five sections in order — **Replies**, **Apps**, **Access**, **Input**, **Window** — plus a privacy one-liner in the sidebar foot. Always-on-top and **Appearance** (Dark / Light / System) live under Window (not on the portrait). Explain as we go / Just the answer live only in Replies. Input shows modality + hold-to-talk key with deferred-voice copy. The privacy gate reads the persisted Apps allowlist on every capture path. Appearance persists in SQLite and drives Rune `ColorScheme`.

## Sub-features

- Replies: Explain as we go / Just the answer; interrupt ladder “Sherpa speaks up” (Only when asked / Also when stuck / Also when I err); Ask Sherpa always allowed
- Apps: editable allowlist (defaults = six editors); Add frontmost app; Reset to the six editors; persisted
- Access: API key + Screen Recording with plain-language fix steps (no Microphone row until hold-to-talk ships; no “preflight” jargon)
- Input: Talk to Sherpa modality + Hold to talk key (Right Option default); deferred voice note until wired
- Window: Appearance Dark/Light/System (SQLite + ColorScheme); Always on top + corner position (Rune `place`)
- Privacy statement in the sidebar foot
- Stageshow mock: `stageshow/examples/sherpa-settings` (additive; does not overwrite `sherpa-demo`)

## How to get to it (user POV)

1. Launch Sherpa (`cargo run` or `open dist/Sherpa.app`).
2. Click portrait **Settings** (or tray → Settings).
3. Confirm sidebar order Replies → Apps → Access → Input → Window and the privacy one-liner in the sidebar foot.
4. Portrait shows Pause / Ask Sherpa / Settings — no mode chips, no **On top** chip.
5. Window → Appearance toggles Dark / Light / System; both themes paint.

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

- `prefs::tests::interrupt_level_gates_cadence_triggers` PASS (focus/heartbeat never auto-speak)
- `prefs::tests::state_db_path_policy_matches_store` PASS
- `prefs::tests::defaults_include_six_editors_and_privacy_copy` PASS
- `prefs::tests::appearance_maps_to_rune_color_scheme_and_dark_flag` PASS
- `store::tests::round_trip_settings_allowlist_and_your_place` PASS (includes Appearance)
- `store::tests::imports_settings_json_then_retires_file` PASS
- `settings::tests::access_copy_is_plain_and_hides_deferred_voice` PASS (drives `apply_access_status` → `access_input_view_model`)
- `settings::tests::appearance_view_model_tracks_prefs_selection` PASS
- `settings::tests::settings_sections_are_sidebar_order` PASS
- `coach::tests::coach_loop_honors_interrupt_level_unless_force_speak` (module id deferred) PASS (fake trigger + fake classifier via `continue_after_cadence_trigger`)
- `capture::allowlist::tests::add_and_remove_frontmost_style_entry` PASS
- smoke-fake still enforces F5 off-list / on-list capture

Live (Tier C): open Settings sidebar, toggle Explain as we go → Just the answer, change interrupt, Add frontmost, set Appearance Light then Dark, toggle Always on top, confirm portrait has no mode chips / no On top.

## Gotchas

- `SHERPA_STATE_DB` applies **only** when `SHERPA_TEST_MODE` is on; without an explicit path, test mode opens a temp SQLite DB under `/tmp`.
- Microphone is hidden until voice ships — do not treat absence as a TCC failure.
- Portrait UX (#8) owns Ask Sherpa portrait/tray rename and `perm.hint()` plain steps; this feature owns Settings Access/Input + model peer prompts.
- Portrait UX may also mock `sherpa-demo`; Settings mocks live in `sherpa-settings` to avoid collisions.
