# Sherpa

macOS pair-coach companion for Project sherpa. A tall portrait window that watches
**allowlisted coding apps only** (VS Code, Zed, Cursor/Grok Build) and comments like a calm
tech lead — sparse by default, pause from day one.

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
| Screen Recording / TCC UX | Works (preflight + prompt, Needs Permission pill, Screen Recording… / Retry) |
| Comment cadence | Event triggers (focus / title / error-idle / 3m heartbeat) + ≥25s hard rate limit |
| Comment now | Portrait / tray force-Speak (bypasses Decisions Skip for dogfood) |
| Spoken audio | macOS `say` when commentary is shown; Pause stops speech |
| Agent harness | **Always Pi Durable** (auto-spawned Node sidecar, SQLite) |
| Settings window | Dedicated window for API key (portrait stays coach-focused) |
| API key | Keychain (`com.zgotsch.sherpa`) preferred; `OPENAI_API_KEY` / `.env` fallback |
| App bundle | `mise run app` → `dist/Sherpa.app` (`com.zgotsch.sherpa`, ad-hoc signed) |
| ScreenCaptureKit | Preferred via `objc2-screen-capture-kit`; sticky CG fallback on TCC/API hard fail |
| CI | GitHub Actions on `macos-latest`: `cargo test` + `clippy -D warnings` + `smoke-fake` |
| Feature map / tests | Tier A cargo tags (F5/F7/F11) + `mise run smoke-fake` (no live OpenAI) |

Outside the allowlist: **no capture, no network**. Permission denied fails soft (no image upload).

## Requirements

- macOS 15+ (tested on 15.5)
- **Node.js ≥22** (sidecar; Homebrew `node` is fine)
- Screen Recording permission for **Sherpa** when using `dist/Sherpa.app` (`com.zgotsch.sherpa`). `cargo run` / `mise run dev` still inherit the launching Terminal/IDE’s TCC identity.
- [mise](https://mise.jdx.dev) or Rust **1.99.1+**
- OpenAI API key in Keychain (**Settings** window) or `OPENAI_API_KEY` / gitignored `.env` fallback

## Run (zero extra env)

```sh
cd ~/projects/sherpa
mise install
# once: Settings → paste key → Save to Keychain
# (dogfood: gitignored .env with OPENAI_API_KEY — loaded even under `open .app`)
mise run app                 # packages + bundles pi-durable under Resources
open dist/Sherpa.app
# cat dist/Sherpa.app/Contents/Resources/GIT_SHA  # must match git rev-parse --short HEAD
# Focus Zed/VS Code/Cursor, then tap Comment now (or tray → Comment now) for a Speak in ~seconds
```

Grant **Screen Recording** to **Sherpa**, then relaunch. No `SHERPA_HARNESS`.
Sherpa auto-spawns `harness/pi-durable` (or the copy inside the app bundle).

Dev without packaging:

```sh
cd harness/pi-durable && npm install   # once
cargo run                              # auto-spawns sidecar from repo tree
```

Headless / CI helpers:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
mise run snap
mise run app
```

GitHub Actions (`.github/workflows/ci.yml`) runs `cargo test` / clippy / `smoke-fake` on a macOS runner (ScreenCaptureKit + objc), after `npm ci` in `harness/pi-durable` for the sidecar health test.

```sh
mise run smoke-fake   # fake capture + Decisions; writes dist/smoke/report.md
```

## Allowlist (bundle IDs)

- `com.microsoft.VSCode` / `com.microsoft.VSCodeInsiders`
- `dev.zed.Zed` / `dev.zed.Zed-Preview`
- `com.todesktop.230313mzl4w4u92` (Cursor / Grok Build on this Mac)
- `com.anysphere.cursor` (newer Cursor builds)

## Layout

```
src/main.rs                 Rune entry + coach thread spawn
src/ui.rs                   Portrait chrome + privacy pill
src/coach.rs                Poll → event cadence → capture → CoachBrain
src/cadence.rs              Focus/title/error-idle/heartbeat triggers + rate limit
src/harness/                Always Pi Durable client + sidecar supervisor
src/capture/                Allowlist, NSWorkspace, ScreenCaptureKit + CGWindowList, TCC helpers
src/attention.rs / overlay  Normalized region + transient ring
src/openai/                 Types + commentary parse
src/speech.rs               macOS system speech (`say`) for spoken comments
src/secrets.rs              Keychain + OPENAI_API_KEY resolution
harness/pi-durable/         Node sidecar: Durable + Codemode + models.classify
macos/Info.plist            .app identity (com.zgotsch.sherpa)
macos/Sherpa.entitlements   Unsandboxed; Screen Recording is TCC
```

## Privacy

- Images only from allowlisted editor windows — **not** full desktop.
- Pause = hard stop on capture, network, speech, and new comments (SHE-18; no separate Mute).
- Status pill: Idle / Watching `{app}` / Sending / Needs Screen Recording / Paused.
