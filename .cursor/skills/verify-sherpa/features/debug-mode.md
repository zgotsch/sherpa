# Debug mode

Opt-in live pipeline strip. Off by default: Settings → General → Debug, or `SHERPA_DEBUG=1` for that run. When off, the portrait shows no debug chrome. When on, a collapsible strip reads the real decide-loop snapshot (focused app, allowlist, interrupt, events/batch, stall/pause window, gates, last auto-judge).

## Sub-features

- `debug-toggle` — persisted SQLite pref `debug_mode`, default off.
- `debug-env` — `SHERPA_DEBUG=1` enables the strip without writing prefs.
- `debug-live` — snapshot published from the real activity engine after focus/HID ingest.
- `debug-gates` — `paused`, `secure_input`, `not_allowlisted`, `only_when_asked`, `cooldown`, `AFK`.

## How to get to it (user POV)

- Settings → General → Debug.
- Launch with `SHERPA_DEBUG=1`.
- Portrait strip labelled Debug, above the Ask composer.

## Driving it with cargo test / live E2E

- `cargo test debug::` — snapshot updates across focus/allowlist, batch counts, stall, `secure_input`, `OnlyWhenAsked`, and judge outcomes.
- `mise run e2e` with `SHERPA_DEBUG=1` — control `status.debug` must move when the testing editor is focused and typed into, then show `not_allowlisted` / `paused` on those live switches.

## Gotchas

- `cargo test` does not paint the strip. Live proof is `status.debug` from the real binary.
- Env override does not persist. The Settings toggle stays at the SQLite value.
- Copy says focused, never frontmost.
