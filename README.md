# Sherpa

macOS pair-coach companion for Project sherpa. A tall portrait window that watches
**allowlisted coding apps only** (VS Code, Zed, Cursor/Grok Build) and comments like a calm
tech lead — sparse by default, mute/pause from day one.

Built with **[Rune](https://github.com/anomalyco/rune)** (Rust GPU UI). Not SwiftUI.

## Status (MVP path)

| Area | State |
|---|---|
| Portrait companion window | Works |
| Mute / pause / always-on-top | Works (hard-stops capture + network) |
| Frontmost allowlist gate | Works (NSWorkspace bundle IDs) |
| Window image capture | Works via CGWindowList (allowlisted PID only) |
| OpenAI Decisions speak/skip | Works (`POST /v1/decisions`, + `worth_highlighting`) |
| Commentary when speak | Works (`POST /v1/responses`, JSON + optional region) |
| Attention highlight overlay | Works (transient click-through ring over normalized region) |
| Screen Recording / TCC UX | Works (preflight + prompt, Needs Permission pill, Open Settings / Retry) |
| Comment cadence | Event triggers (focus / title / error-idle / 3m heartbeat) + ≥25s hard rate limit |
| Agent harness | Default **Direct** OpenAI (zero-config); opt-in **Pi Durable** (`SHERPA_HARNESS=pi-durable`) runs Decisions + GenerationTask commentary inside Durable |
| API key | Keychain (`com.zgotsch.sherpa`) preferred; `OPENAI_API_KEY` env fallback |
| App bundle | `mise run app` → `dist/Sherpa.app` (`com.zgotsch.sherpa`, ad-hoc signed) |
| ScreenCaptureKit crate | Not used yet (crate needs newer Metal SDK than macOS 15.5) |

Outside the allowlist: **no capture, no network**. Permission denied fails soft (no image upload).

## Requirements

- macOS 15+ (tested on 15.5)
- Screen Recording permission for **Sherpa** when using `dist/Sherpa.app` (`com.zgotsch.sherpa`). `cargo run` / `mise run dev` still inherit the launching Terminal/IDE’s TCC identity.
- [mise](https://mise.jdx.dev) or Rust **1.99.1+**
- OpenAI API key in Keychain (portrait **API key** panel) or `OPENAI_API_KEY` env fallback

## Run

```sh
cd ~/projects/sherpa
mise install
export OPENAI_API_KEY=sk-...   # never commit this
mise run dev                   # or: cargo run
```

Focus VS Code / Zed Preview / Grok Build. Status should move Idle → Watching → Sending.
Mute/Pause stop capture immediately.

### Packaged app (recommended for Screen Recording)

`cargo run` inherits TCC from Terminal/Cursor. For Sherpa’s own bundle id:

```sh
mise run app                 # or: bash scripts/package-app.sh
open dist/Sherpa.app
```

Grant **Screen Recording** to **Sherpa** in System Settings, then relaunch.

**API key (Keychain):** open the portrait **API key** panel → paste once → **Save to Keychain** → relaunch anytime without shell env. Clear with **Clear Keychain**. `OPENAI_API_KEY` still works as fallback.

### Pi Durable brain (opt-in / intended)

| | Env | Notes |
|---|---|---|
| **Default** | unset / `SHERPA_HARNESS=direct` | In-process OpenAI Decisions + Responses (transitional, zero-config) |
| **Intended** | `SHERPA_HARNESS=pi-durable` | Durable task `sherpa.coach-turn`: Decisions phase + GenerationTask commentary |

```sh
cd harness/pi-durable && npm install && npm start   # :8787
# other terminal:
export SHERPA_HARNESS=pi-durable
# optional: SHERPA_PI_DURABLE_URL=http://127.0.0.1:8787
mise run app   # or cargo run
```

Headless / CI helpers:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
mise run snap
mise run app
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
src/harness/                CoachBrain trait; Direct + Pi Durable clients
src/capture/                Allowlist, NSWorkspace, CGWindowList, TCC helpers
src/attention.rs / overlay  Normalized region + transient ring
src/openai/                 Decisions + Responses HTTP clients
src/secrets.rs              Keychain + OPENAI_API_KEY resolution
harness/pi-durable/         Node sidecar on @earendil-works/pi-durable (SQLite)
macos/Info.plist            Future .app identity (com.zgotsch.sherpa)
macos/Sherpa.entitlements   Unsandboxed; Screen Recording is TCC
```

## Privacy

- Images only from allowlisted editor windows — **not** full desktop.
- Pause / mute = hard stop on capture + network.
- Status pill: Idle / Watching `{app}` / Sending / Needs Screen Recording / Muted / Paused.
