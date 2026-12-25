# Sherpa verification map

Maintained source for verifying user-facing Sherpa behavior. Read this index before driving the app, then use the matching feature file as the recipe.

## Baseline preconditions

- macOS 15+ for live UI / Screen Recording / codesign DR checks.
- Headless CI suite may run on `macos-latest` for: `cargo test`, `cargo clippy`, `smoke-fake`, sidecar `npm test`, signing stamp determinism.
- Live-app E2E (`mise run e2e`) launches the real Sherpa binary and testing editor on `macos-latest`. Missing TCC grants are reported as `SKIP_TCC`; `install_live()` still runs.
- Set `SHERPA_TEST_MODE=1` and an ephemeral `SHERPA_PI_DURABLE_PORT` / `SHERPA_PI_DURABLE_DATA` so concurrent agents do not share tray, Keychain, or SQLite. Test mode does not skip live observers in the real binary.
- Put evidence under `SHERPA_VERIFY_EVIDENCE` (default `dist/verify/<run>/`).
- Run `bash .cursor/skills/verify-sherpa/scripts/doctor.sh` before any live drive.
- Never drive an instance that was not started by this verification run.

## Driving conventions

- Start every recipe from baseline unless its preconditions say otherwise.
- Prefer chip labels and tray menu ids over coordinates.
- Treat every command as literal.
- Headless actions go through `cargo test`, `cargo run -- --smoke-fake`, sidecar `npm test`, and CLI flags.
- Live-app E2E goes through `mise run e2e` (testing editor sockets + Sherpa `SHERPA_E2E_CONTROL`).
- Live portrait actions use the chips or tray menu.
- Restore disposable Keychain items created under test service names; keep proof artifacts.

## Proof and skip reporting

- Capture the user action and the resulting state, not only the final screen.
- CLI proof includes command, stdout, stderr, and exit code.
- Privacy proof includes a network-trap / smoke row showing **zero** outbound calls when paused or off-allowlist.
- Record the feature ID and entry point with every artifact.
- Report an unreachable path with the unmet precondition — do not claim a different path verified it.

## Feature entry contract

Each feature file starts with an H1 and one paragraph of user-visible behavior, then exactly four H2s: `Sub-features`, `How to get to it (user POV)`, `Driving it with <harness>`, `Gotchas`.

## Features

- [Pause and privacy gate](./pause-and-privacy-gate.md) — F2, F5, F11, tray Pause
- [Ask Sherpa](./ask-sherpa.md) — SHE-20 force-Speak + tell Sherpa your place (was Comment now)
- [Comment now](./comment-now.md) — legacy name; see Ask Sherpa
- [Decide path and Sherpa card](./coach-decisions-and-sherpa.md) — F6, F7, sidecar contract
- [Screen Recording permission](./screen-recording-permission.md) — TCC CLI + classifier
- [Packaging and CLI](./packaging-and-cli.md) — signing stability, smoke-fake, mise tasks
- [Live-app E2E](./live-e2e.md) — real Sherpa binary, testing editor, TCC reporting
- [Debug mode](./debug-mode.md) — opt-in live pipeline strip
- [Speak](./speak.md) — hold until TTS replacement (minimal CI only)
