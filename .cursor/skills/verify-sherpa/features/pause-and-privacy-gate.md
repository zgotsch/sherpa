# Pause and privacy gate

Pause hard-stops capture, network, speech, and new comments. Outside the allowlist Sherpa stays Idle and never images the frontmost app or calls the sidecar.

## Sub-features

- `pause-chip` toggles Pause from the portrait.
- `pause-tray` toggles Pause from the menu-bar check item.
- `allowlist-gate` only images six editor bundle ids.
- `status-pill` never claims Watching while paused.
- `network-trap` asserts zero outbound coach calls when paused or off-list.

## How to get to it (user POV)

- Click the portrait **Pause** chip.
- Choose **Pause** in the menu-bar tray menu.
- Focus Safari (or any non-allowlisted app) while unpaused.
- Focus Zed / VS Code / Cursor while unpaused.

## Driving it with smoke-fake / cargo

Preconditions:

- Repo builds on this machine.
- `doctor.sh` not required for headless rows.

- **Paused outbound block.** Run `cargo test f11_pause_blocks_outbound` and `cargo test f5_f11_may_run_outbound`. Both pass.
- **Live-path privacy gate.** Run `cargo test live_loop_outbound_path_no_capture_or_model`. Both paused and offlist cases must show zero captures and zero model calls.
- **Smoke privacy rows.** Run `cargo run -- --smoke-fake`. `dist/smoke/report.md` shows PASS for `pause_blocks_outbound`, `pause_halts_capture`, `fake_capture_offlist`, `privacy_gate_no_network`.
- **Allowlisted path allowed.** Same report shows PASS for `privacy_gate_allows_when_watching` and `fake_capture_allowlisted`.
- **Live Pause (Mac).** Launch with `SHERPA_TEST_MODE=1`, click **Pause**, confirm pill `Paused` and footer mentions no capture/network. Focus Zed — pill stays Paused. Proof: screenshot under `$SHERPA_VERIFY_EVIDENCE/pause.png`.

## Gotchas

- Allowlist is hardcoded in `src/capture/allowlist.rs` today — edit + rebuild to change it (no Settings UI).
- Off-allowlist success is **Idle + no network**, not an error toast.
- `cargo run` inherits the terminal's Screen Recording TCC identity — packaged `.app` is required for real capture proof.
- Do not treat a Skip message in Sherpa's card as proof the privacy gate held; use the network-trap / smoke rows.
