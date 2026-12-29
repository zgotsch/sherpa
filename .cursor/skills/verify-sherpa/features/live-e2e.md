# Live-app E2E

The live suite launches the real `sherpa` binary with OS hooks on, drives a real AppKit testing editor, and stubs only the sidecar model boundary. `SHERPA_TEST_MODE=1` isolates tray id, Keychain, SQLite, and sidecar port. It does not skip `install_live()`, the HID tap, observer threads, `sherpa-decide`, or persistence.

## Sub-features

- `testing-editor` — scriptable AppKit window (`com.zgotsch.sherpa.testing-editor`) plus a non-allowlisted sibling app.
- `live-hooks` — `sherpa-activity-ax`, `sherpa-activity-focus`, HID tap install, `sherpa-decide`.
- `privacy-live` — non-allowlisted switch and Pause produce zero stub `/v1/activity/judge` or `/v1/coach/turn` posts.
- `tcc-report` — hosted runners print `UNMOCKED` vs `SKIP_TCC` instead of silently skipping core launch.
- `titlebar-inset` — live `status.inset` / `status.title_x` prove `title_x >= inset + 12` on macOS.
- `history-toggle` — seed populated history, then toggle collapsed → expanded → collapsed.
- `debug-live` — `SHERPA_DEBUG=1` status.debug tracks real testing-editor events, off-list, Pause, and judge.
- `os-hook-health` — live `hid_tap::tap_active()` / Accessibility state drives portrait banner + `hid_tap_off` / `ax_off`; banner and gates clear when the hook is active. Failed HID install retries on the UI run loop after Input Monitoring is granted.
- `os-hook-layout` — live E2E disables the real HID tap, measures `status.layout` while `HookHealth` is blocked (banner under the titlebar, place shifted by the banner height), then waits for production retry to restore the tap and confirms the banner clears. The suite fails if the blocked state is never observed.
- `portrait-frame` — after a live move, CoreGraphics origin+size stay put across editor refocus (`raise_without_focus`), hide/show, Always on top, and still jump when Settings changes Window position.

## How to get to it (user POV)

- Terminal: `mise run e2e` on a Mac.
- CI: `macos-latest` job step `live-app E2E (real Sherpa + testing editor)`.

## Driving it with scripts / mise

Preconditions:

- macOS, Xcode `swiftc`, Node ≥22, built `target/debug/sherpa`.
- No other `sherpa` / `Sherpa.app` process. The suite refuses to start rather than touching dogfood.
- `SHERPA_TEST_MODE=1`, `SHERPA_E2E=1`, disposable `SHERPA_STATE_DB`, stub `SHERPA_PI_DURABLE_URL`.

- **Full suite.** `mise run e2e` → `dist/e2e/<timestamp>/report.md` with `passed=` / `failed=` / `skipped_tcc=`. The summary lists only `UNMOCKED` lines that ran and passed.
- **Break proofs.** `bash scripts/e2e/prove-breaks.sh` shows a leaked SQLite row and a killed process fail the privacy and shutdown checks.
- **Stub only.** `node --test harness/e2e/stub-sidecar.test.mjs`.
- **TCC.** Accessibility, Input Monitoring, and Screen Recording are reported from the live Sherpa process. Missing grants skip only the steps that need that grant. Launch, `install_live`, thread startup, FFI attach attempt, focus observer, editor lifecycle, SQLite activity rows, and privacy switches still run.

## Gotchas

- `cargo test` still skips live taps via `cfg(test)`. That is not the live-app suite.
- `--smoke-fake` never calls `install_live()`. Do not treat it as live observer proof.
- Never `pkill Sherpa`. Cleanup kills only PIDs recorded by this run.
- Testing editor allowlisting happens only when both `SHERPA_TEST_MODE` and `SHERPA_E2E` are on.
