# Debug mode

Opt-in live pipeline strip. Off by default: Settings → General → Debug, or `SHERPA_DEBUG=1` for that run. When off, the portrait shows no debug chrome. When on, a collapsible strip reads the real decide-loop snapshot (focused app, allowlist, interrupt, events/batch, stall/pause window, gates, last auto-judge).

## Sub-features

- `debug-toggle` — persisted SQLite pref `debug_mode`, default off.
- `debug-env` — `SHERPA_DEBUG=1` enables the strip without writing prefs.
- `debug-live` — snapshot published from the real activity engine after focus/HID ingest.
- `debug-gates` — `hid_tap_off`, `ax_off`, `paused`, `secure_input`, `not_allowlisted`, `only_when_asked`, `cooldown`, `AFK`.

## How to get to it (user POV)

- Settings → General → Debug.
- Launch with `SHERPA_DEBUG=1`.
- Portrait strip labelled Debug, above the Ask composer.

## Driving it with cargo test / live E2E

- `cargo test debug::` — snapshot updates across focus/allowlist, batch counts, stall, `secure_input`, `OnlyWhenAsked`, and judge outcomes. Identical focus polls plus Tick leave `incoming_events` unchanged; HID or AX raises it.
- `mise run e2e` with `SHERPA_DEBUG=1` — `status.debug.incoming_events` must stay flat across idle focus polls, then rise after real testing-editor typing (HID if Input Monitoring is granted; otherwise AX or the focus switch). Missing Input Monitoring is `SKIP_TCC`, not an UNMOCKED HID claim. When the HID tap is inactive, `status.debug.gates` includes `hid_tap_off` and the portrait banner reports Input Monitoring; both clear when `hid_tap` is true. Same for Accessibility / `ax_off`. Then show `not_allowlisted` / `paused` on those live switches. After `set_interrupt`, `status.debug.interrupt` must match the live setting immediately.

## Gotchas

- `cargo test` does not paint the strip. Live proof is `status.debug` from the real binary.
- Interrupt on the strip and `status.debug` is the current Settings value, even if the decide loop is between turns.
- `hid_tap_off` / `ax_off` on the strip and `status.debug.gates` follow live `HookHealth` (same source as the portrait banner), even if the decide loop is between turns.
- Env override does not persist. The Settings toggle stays at the SQLite value.
- Copy says focused, never frontmost.
