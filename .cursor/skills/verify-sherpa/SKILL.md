---
name: verify-sherpa
description: Drive and prove Sherpa (macOS Rune pair-coach) via CLI harnesses, smoke-fake, cargo tests, and the Pi Durable sidecar contract. Use when verifying privacy gates, Comment now, Screen Recording CLI, packaging stamps, or any mapped feature before shipping.
---

# Verify Sherpa

Sherpa is a **macOS desktop companion** (Rune GPU UI + menu-bar tray) with a **Node Pi Durable sidecar**. Primary verification surfaces are CLI flags, `cargo test`, `smoke-fake`, and sidecar unit tests. Live portrait clicks need a Mac with Accessibility; treat those as Tier C.

Never drive a shared live dogfood instance. Prefer `SHERPA_TEST_MODE=1` (disposable tray id + Keychain service) and an ephemeral sidecar port/data dir.

## Launch

From the repo root (`~/projects/sherpa` or a worktree):

```bash
cd harness/pi-durable && npm ci   # once per checkout
export SHERPA_TEST_MODE=1
export SHERPA_PI_DURABLE_PORT="${SHERPA_PI_DURABLE_PORT:-18787}"
export SHERPA_PI_DURABLE_DATA="${SHERPA_PI_DURABLE_DATA:-/tmp/sherpa-verify-$$/pi-data}"
export SHERPA_VERIFY_EVIDENCE="${SHERPA_VERIFY_EVIDENCE:-dist/verify/$(date +%Y%m%d-%H%M%S)}"
mkdir -p "$SHERPA_VERIFY_EVIDENCE" "$SHERPA_PI_DURABLE_DATA"

# Headless / CI-safe launch paths (no portrait window):
cargo test
cargo run -- --smoke-fake
(cd harness/pi-durable && npm test)
bash scripts/check-signing-stability.sh

# Optional live companion (Mac UI) — refuse if another Sherpa tray is already up:
bash .cursor/skills/verify-sherpa/scripts/doctor.sh
SHERPA_PI_DURABLE_URL="http://127.0.0.1:${SHERPA_PI_DURABLE_PORT}" cargo run
```

Ready signals:

- `cargo test` exits 0
- smoke-fake prints `sherpa smoke-fake: N passed, 0 failed` and writes `dist/smoke/report.md`
- sidecar health (when spawned): `GET http://127.0.0.1:$PORT/health` → `{"ok":true,"harness":"pi-durable",...}`
- live app: portrait appears and menu-bar tray tooltip is `Sherpa` / `Sherpa · paused`

Teardown: kill only the `cargo run` / `Sherpa` PID you started and the sidecar child you spawned (see Cleanup). Proof under `SHERPA_VERIFY_EVIDENCE` and `dist/smoke/` must survive.

## Doctor

```bash
bash .cursor/skills/verify-sherpa/scripts/doctor.sh
```

Requires: macOS, Rust toolchain, Node ≥22, `harness/pi-durable/node_modules`, and **no** foreign process listening on the chosen sidecar port unless `SHERPA_PI_DURABLE_URL` points at a sidecar this run started. Exit non-zero if another instance owns the default tray / port without test-mode isolation.

## Drive

| Goal | Command / handle |
| --- | --- |
| Privacy gate (F5/F11) | `cargo run -- --smoke-fake` — assert `privacy_gate_no_network` PASS in `dist/smoke/report.md` |
| Ask Sherpa (SHE-20) | `cargo test she20_` / `thinking_label` / `lead_history` — plus smoke `comment_now_paused` / `comment_now_no_key` |
| Sidecar decisions (F7) | `cd harness/pi-durable && npm test` |
| Screen Recording CLI | `cargo run -- --check-screen-permission`; `cargo run -- --diagnose-screen-permission` (exit 0/1/2) |
| Signing stamp | `bash scripts/check-signing-stability.sh` |
| Live Pause / Ask Sherpa | Portrait chips `Pause`, `Ask Sherpa`, `Send`, `Mic` or tray menu ids `pause`, `comment` |

Prefer these stable handles over coordinates: chip labels `Pause`, `Ask Sherpa`, `Send`, `Mic`, `Settings`, `Screen Recording…`, `Recheck`; tray menu ids `show` / `hide` / `comment` / `settings` / `pause` / `quit`.

## Evidence

Store under `$SHERPA_VERIFY_EVIDENCE` (default `dist/verify/<timestamp>/`):

- `dist/smoke/report.md` (smoke-fake table)
- CLI stdout/stderr + exit codes for permission flags
- `dist/verify/signing/stamp*.txt` and optional designated-requirement dumps
- Node test TAP output
- For live UI: screenshot of portrait with status pill visible + note of tray tooltip

Proof standards: exercise the user path (or the documented headless stand-in); capture action + resulting state; verify side effects (no network when paused/off-list, report file written). Mocks only at production boundaries (fake capture / fake Decisions / stubbed classifier).

## Cleanup

```bash
bash .cursor/skills/verify-sherpa/scripts/cleanup.sh
```

Kills only PIDs recorded in `$SHERPA_VERIFY_EVIDENCE/pids.txt` by Launch/doctor helpers. Never `pkill Sherpa` by name. Leaves `dist/smoke/` and `$SHERPA_VERIFY_EVIDENCE` in place.

## Helpers

- `.cursor/skills/verify-sherpa/scripts/doctor.sh` — read-only readiness
- `.cursor/skills/verify-sherpa/scripts/cleanup.sh` — tear down recorded PIDs
- `.cursor/skills/verify-sherpa/scripts/run-headless.sh` — one-shot CI-equivalent suite + copy evidence
- `scripts/check-signing-stability.sh` — packaging stamp / DR check

## Feature map

See [`features/README.md`](features/README.md). Keep the map honest via `/maintain-verification-skill` when UX changes.

## Isolation / test mode

| Knob | Default | Test mode |
| --- | --- | --- |
| `SHERPA_TEST_MODE` | off | `1` → disposable tray + Keychain names |
| `SHERPA_TRAY_ID` | ignored unless test mode | override or auto `…test.<pid>` (test mode only) |
| `SHERPA_KEYCHAIN_SERVICE` | ignored unless test mode | override or auto `…test.<pid>` (test mode only) |
| `SHERPA_PI_DURABLE_PORT` / `URL` | `8787` | use ephemeral port |
| `SHERPA_PI_DURABLE_DATA` | `harness/pi-durable/data` | temp dir per run |

Two product instances without these knobs **must not** run side by side.
