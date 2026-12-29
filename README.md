# Sherpa

macOS companion for Project sherpa. A tall portrait window that watches
**allowlisted coding apps only** (VS Code, Zed, Cursor/Grok Build) and comments like a calm
Sherpa — sparse by default, pause from day one.

Built with **[Rune](https://github.com/anomalyco/rune)** (Rust GPU UI). Not SwiftUI.

## Status (MVP path)

| Area | State |
|---|---|
| Portrait companion window | Works |
| Pause / always-on-top | Pause hard-stops capture, network, speech, comments |
| Frontmost allowlist gate | Works (NSWorkspace bundle IDs) |
| Window image capture | ScreenCaptureKit preferred; CGWindowList fallback (allowlisted PID only) |
| Decisions speak/skip | **Pi Durable** `models.classify` (GPT-6 Luna / openai-decisions) |
| Commentary when speak | GenerationTask inside Durable (Responses fallback) |
| Attention highlight overlay | Works (transient click-through ring over normalized region) |
| Screen Recording / TCC UX | Works (preflight + one prompt; Settings-on/preflight-off → toggle+relaunch guidance) |
| Comment cadence | Event wake (HID / focus / AX); speak-up from judged batches, not focus or heartbeat |
| Ask Sherpa | Portrait / tray force-Speak (typed Send; bypasses Decisions Skip). TTS v2 later |
| Spoken audio | Deferred to TTS v2 — Sherpa card text is the surface; Pause still stops any speech |
| Agent harness | **Always Pi Durable** (auto-spawned, SQLite) |
| Settings window | Sidebar five sections + Appearance (Dark/Light/System) |
| API key | Keychain (`com.zgotsch.sherpa`); `OPENAI_API_KEY` / `.env` fallback |
| App bundle | `mise run app` → `dist/Sherpa.app` |
| ScreenCaptureKit | Preferred via `objc2-screen-capture-kit`; sticky CG fallback on TCC/API hard fail |
| CI | GitHub Actions on `macos-latest`: `cargo test` + `clippy` + `smoke-fake` + sidecar `npm test` + signing stamp + Screen Recording CLI smoke |
| Feature map / tests | `.cursor/skills/verify-sherpa/` + Tier A cargo tags + `mise run smoke-fake` / `mise run verify-headless` |

Outside the allowlist: **no capture, no network**. Permission denied fails soft (no image upload).

## Setup

- macOS 15+
- Node.js for the Pi Durable sidecar (`mise` / Homebrew)
- Screen Recording for **Sherpa** (`com.zgotsch.sherpa`) when launching the `.app`
- Rust via [mise](https://mise.jdx.dev) (toolchain pinned in-repo)
- OpenAI API key via **Settings** (Keychain) or local `.env`

```sh
cd ~/projects/sherpa
mise install
mise run app
open dist/Sherpa.app
```

Dev without packaging:

```sh
cd harness/pi-durable && npm install   # once
cargo run
```

Checks:

```sh
cargo test
# Hegel (`hegeltest`) property tests run in the same `cargo test`.
# No Python, Hegel CLI, or extra server. CI uses Hegel's `ci` profile
# (derandomized). Failures print a reproduce blob.
cargo clippy --all-targets -- -D warnings
mise run smoke-fake
mise run sidecar-test
mise run signing-check
mise run e2e
# or the full headless suite with evidence under dist/verify/:
mise run verify-headless
```

Agents: use project skill `.cursor/skills/verify-sherpa/` (feature map + doctor/drive/cleanup).
Use `sherpa-ui-copy` for any user-visible interface string.
All copy in a new or revised mock is written with `sherpa-ui-copy`.
For parallel runs set `SHERPA_TEST_MODE=1` plus ephemeral `SHERPA_PI_DURABLE_PORT` / `SHERPA_PI_DURABLE_DATA`.
`SHERPA_TRAY_ID` / `SHERPA_KEYCHAIN_SERVICE` / `SHERPA_STATE_DB` apply **only** when `SHERPA_TEST_MODE` is on.
Test mode isolates those identities. It does not skip live `install_live()` observers in the real Sherpa binary.
`mise run e2e` drives a scriptable testing editor against that live runtime and stubs only the sidecar model boundary.

## App state (SQLite)

All persisted Sherpa state lives in one SQLite DB:

`$HOME/Library/Application Support/com.zgotsch.sherpa/sherpa.db`

Settings, allowlist, conversation history, and **your place**. A legacy
`settings.json` in that folder is imported once, then deleted. Under
`SHERPA_TEST_MODE`, the DB is a temp path (or `SHERPA_STATE_DB` when set).

## Allowlist (bundle IDs)

The capture allowlist defaults to six editors and is **editable in Settings → Apps**
(persisted in the SQLite state DB). Every capture path
(`MacCaptureBackend::capture_frame`, outbound decide turn, smoke fake) calls
`is_allowed` / refuses `NotAllowlisted` before imaging. Always-on-top lives under
Settings → Window (not on the portrait).

- `com.microsoft.VSCode` / `com.microsoft.VSCodeInsiders`
- `dev.zed.Zed` / `dev.zed.Zed-Preview`
- `com.todesktop.230313mzl4w4u92` (Cursor / Grok Build on this Mac)
- `com.anysphere.cursor` (newer Cursor builds)

## Layout

```
src/main.rs                 Rune entry + decide-loop thread spawn
src/ui.rs                   Portrait chrome + privacy pill
src/coach.rs                Event wake → judged batch / Ask Sherpa → capture → brain
src/cadence.rs              Rate-limit helpers; focus/heartbeat never auto-speak
src/activity/               HID/focus/AX capture, presence, batches, SQLite buffer, judge ladder
src/hid_tap.rs              Shared Input Monitoring listen tap (shortcuts + HID)
src/harness/                Always Pi Durable client + sidecar supervisor
src/capture/                Allowlist, NSWorkspace, ScreenCaptureKit + CGWindowList, TCC helpers
src/attention.rs / overlay  Normalized region + transient ring
src/openai/                 Types + commentary parse
src/speech.rs               macOS system speech (`say`) for spoken comments
src/secrets.rs              Keychain + OPENAI_API_KEY resolution
src/settings.rs             Settings window
harness/pi-durable/         Pi Durable sidecar
macos/Info.plist            .app identity (com.zgotsch.sherpa)
macos/Sherpa.entitlements   Unsandboxed; Screen Recording is TCC
stageshow/                  Product demo (Stageshow kit + scene)
```

## Privacy

- Images only from allowlisted editor windows — **not** full desktop.
- Pause = hard stop on capture, network, speech, and new comments.
- Status pill: Idle / Watching `{app}` / Thinking / Paused. Missing Screen Recording, Input Monitoring, or Accessibility uses the top portrait banner.
- Quiet **your place** line (inferred or user-told; empty fine) + plain conversation history — not a task manager.
