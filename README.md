# Sherpa

macOS pair-coach companion for Project sherpa. A tall portrait window that watches
**allowlisted coding apps only** (VS Code, Zed, Cursor/Grok) and comments like a calm
tech lead — sparse by default, mute/pause from day one.

Built with **[Rune](https://github.com/anomalyco/rune)** (Rust GPU UI). Not SwiftUI.

## Status (scaffold)

| Area | State |
|---|---|
| Portrait companion window | Works |
| Mute / pause / always-on-top chrome | Works (UI + window level) |
| Placeholder commentary | Works |
| Frontmost-app allowlist | Stub (bundle ID placeholders) |
| ScreenCaptureKit window capture | Stub behind `CaptureBackend` |
| OpenAI Decisions API speak/skip | Request shape + interpret stub |
| Commentary generation | Request shape stub |
| API key | `OPENAI_API_KEY` env; Keychain stub |

No frames leave the machine yet. Silence outside the allowlist is intentional.

## Requirements

- macOS (primary)
- [mise](https://mise.jdx.dev) (installs pinned Rust **1.99.1** + optional compile cache)
- Or any Rust **1.99.1+** toolchain via `rustup` / `rust-toolchain.toml`

## Run

```sh
cd ~/projects/sherpa
mise install          # Rust 1.99.1 + clippy/rustfmt (+ mr-boxington cache)
mise run dev          # open the portrait window
# or without mise:
cargo run
```

Headless smoke (no window server needed for tooling flags Rune supports):

```sh
mise run snap         # writes sherpa.png
cargo test
cargo clippy --all-targets -- -D warnings
```

Optional API key for later live calls (never commit secrets):

```sh
export OPENAI_API_KEY=sk-...
# see .env.example
```

## Layout

```
src/main.rs              Rune app entry (portrait WindowOptions)
src/ui.rs                Mute / pause / on-top + status + comment card
src/capture/             Allowlist + CaptureBackend trait + stub
src/openai/              Decisions + commentary request shapes / stubs
src/secrets.rs           Env + Keychain stub for OPENAI_API_KEY
```

Rune is pinned to a `dev` git rev in `Cargo.toml`. Cargo does not inherit Rune's
`[patch.crates-io]`, so this repo repeats those patches at the same rev. To bump:
change every `rev`, compare with Rune's root `Cargo.toml`, then `cargo update -p rune`.

## Privacy (locked)

- Images only from allowlisted editor windows — **not** full desktop by default.
- Pause / mute = hard stop on capture + network (once wired).
- Status pill: Idle / Watching `{app}` / Sending / Muted / Paused.

## Next milestones

1. Wire NSWorkspace frontmost detection + confirm bundle IDs on-device.
2. ScreenCaptureKit window-scoped capture behind `CaptureBackend`.
3. Live `POST /v1/decisions` + thin commentary when speak wins.
4. First-run Screen Recording disclosure + Keychain-backed key UX.
