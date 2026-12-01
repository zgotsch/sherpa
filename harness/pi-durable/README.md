# Sherpa × Pi Durable sidecar

Long-term coach harness for Sherpa. **Not** a bespoke forever-loop in `coach.rs`.

Decisions + commentary run **inside** Durable:

1. Durable task `sherpa.coach-turn`
2. OpenAI **Decisions** in the `decide` phase (same thresholds as Rust Direct)
3. Commentary via **GenerationTask** when speak/highlight wins (Responses API fallback)
4. Tools `sherpa_decisions` / `sherpa_commentary` share those call sites for model/tool callers

## Package

- **`@earendil-works/pi-durable`** — durable agent harness (conversations, tasks, resume)
- Related: `@earendil-works/pi-ai`, `@earendil-works/chord`, `@earendil-works/pi-schema`
- SQLite via `@earendil-works/pi-durable/storage/sqlite/node`

## Run

```sh
cd harness/pi-durable
npm install
npm start
# listens on http://127.0.0.1:8787
```

Then in Sherpa:

```sh
export SHERPA_HARNESS=pi-durable
# optional: SHERPA_PI_DURABLE_URL=http://127.0.0.1:8787
open ../../dist/Sherpa.app   # or cargo run
```

## Default vs opt-in (Rust shell)

| Brain | Env | Role |
|---|---|---|
| **Direct OpenAI** | `SHERPA_HARNESS=direct` or unset | **Default** — zero-config in-process brain (transitional) |
| **Pi Durable** | `SHERPA_HARNESS=pi-durable` | **Opt-in / intended architecture** — real coach path once sidecar is up |

## API

`GET /health` → `{ ok, harness, brain, tools }`

`POST /v1/coach/turn`

```json
{
  "image_data_url": "data:image/png;base64,…",
  "app_label": "Zed",
  "window_title": "main.rs — sherpa",
  "openai_api_key": "…"
}
```

Response:

```json
{
  "decisions": { "model": "…", "answers": [ … ] },
  "commentary": "{ \"comment\": \"…\", \"attention\": null }"
}
```

Each turn is a Durable task with SQLite transcript entries (`sherpa.coach.decisions` / `sherpa.coach.commentary`) under `./data/sherpa-coach.sqlite`.
