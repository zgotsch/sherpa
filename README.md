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
| Rate limit | ~45s between decide attempts |
| API key | `OPENAI_API_KEY` env (Keychain later) |
| ScreenCaptureKit crate | Not used yet (crate needs newer Metal SDK than macOS 15.5) |

Outside the allowlist: **no capture, no network**.

## Requirements

- macOS 15+ (tested on 15.5)
- Screen Recording permission for the terminal/IDE that launches Sherpa
- [mise](https://mise.jdx.dev) or Rust **1.99.1+**
- `OPENAI_API_KEY` for live commentary

## Run

```sh
cd ~/projects/sherpa
mise install
export OPENAI_API_KEY=sk-...   # never commit this
mise run dev                   # or: cargo run
```

Focus VS Code / Zed Preview / Grok Build. Status should move Idle → Watching → Sending.
Mute/Pause stop capture immediately.

Headless / CI helpers:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
mise run snap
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
src/coach.rs                Poll → capture → Decisions → comment
src/capture/                Allowlist, NSWorkspace, CGWindowList capture
src/openai/                 Decisions + Responses HTTP clients
src/secrets.rs              OPENAI_API_KEY resolution
```

## Privacy

- Images only from allowlisted editor windows — **not** full desktop.
- Pause / mute = hard stop on capture + network.
- Status pill: Idle / Watching `{app}` / Sending / Muted / Paused.
