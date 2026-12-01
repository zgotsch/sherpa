# Sherpa × Pi Durable sidecar

Long-term coach harness for Sherpa. **Not** a bespoke forever-loop in `coach.rs`.

## Package

- **`@earendil-works/pi-durable`** — durable agent harness (conversations, tasks, resume). Prefer this over plain Pi coding-agent for Sherpa session continuity.
- Related: `@earendil-works/pi-ai`, `@earendil-works/chord`, SQLite via `@earendil-works/pi-durable/storage/sqlite/node`.
- Plain **Pi** (`@earendil-works/pi-coding-agent`) is the TUI sibling — useful reference, not Sherpa’s app control plane.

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

Default Sherpa brain remains `SHERPA_HARNESS=direct` (transitional OpenAI calls in-process).

## API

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

Each turn is committed into a Durable root conversation (SQLite under `./data/sherpa-coach.sqlite`) so restarts keep pairing context.
