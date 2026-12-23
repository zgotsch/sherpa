# Sherpa × Pi Durable sidecar

**Always-on decide brain** for Sherpa. SQLite-backed Durable harness.

## Decisions (idiomatic Pi)

Decisions use Pi’s classifier path — the same API Codemode exposes as
`models.classify()` (Armin: classify/image APIs live on the harness side, not as
regular tools):

- Extension: `@earendil-works/pi-durable/codemode` (`createCodemodeExtension`)
- Model: OpenAI `gpt-6-luna` (`openai-decisions` → `POST /v1/decisions`)
- Durable task `sherpa.decide-turn` calls `runtime.models.classify(...)` in its
  `decide` phase, then optional GenerationTask commentary

There is **no** Direct OpenAI / `SHERPA_HARNESS` escape hatch in the Rune app.

## Run (usually automatic)

Sherpa auto-spawns this sidecar. Manual:

```sh
cd harness/pi-durable
npm install
npm start   # http://127.0.0.1:8787
```

Needs **Node ≥22** on the machine (`brew install node` or `SHERPA_NODE=...`).

## Zero-config app path

1. Save OpenAI API key in Sherpa’s Keychain panel (or `OPENAI_API_KEY` once).
2. `mise run app` / `open dist/Sherpa.app` (bundles this package under Resources).
3. Grant Screen Recording to **Sherpa**.

No `SHERPA_HARNESS` env. Optional overrides: `SHERPA_PI_DURABLE_URL`,
`SHERPA_PI_DURABLE_DIR`, `SHERPA_NODE`.

## API

`GET /health` → `{ ok, harness, brain, decisions: "models.classify", storage: "sqlite" }`

`POST /v1/coach/turn` → `{ gate: { speak, highlight, situation, … }, commentary }`

`POST /v1/activity/judge` → `{ judge: { activity, stuck, likely_mistake, speak, … }, commentary }`
Judge runs only when a mechanical batch is judged. The request carries the compact
batch, recent bounded timeline, and a screenshot captured for that judgment.
