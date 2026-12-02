# Sherpa design mocks (living source of truth)

Approved design-r3 Stageshow scene + stills. UI PRs must update the mock in the
same PR **or** explain why the mock is already right.

All copy in a new or revised mock is written with `sherpa-ui-copy`.

| Path | Role |
|---|---|
| `scene/` | Stageshow scene (`v.css`, `index.tsx`, `content.ts`) |
| `stills/r3/` | Approved stills at 2× (Inter, ~372pt portrait) |
| `theme.json` | Colour + number tokens consumed by `src/theme.rs` |
| `metrics.json` | Geometry assertions + fidelity gate config |
| `scripts/` | Re-render stills / regenerate tokens |

## Re-render stills

From the repo root (Stageshow playground must resolve the scene — see
`scripts/render-stills.mjs`):

```sh
node design/scripts/render-stills.mjs
# or
npm run design:stills
```

Re-render in **Inter @ 372pt** when changing layout density so CI compares like
with like.

## Regenerate theme.json from v.css

```sh
node design/scripts/gen-theme-from-v-css.mjs
```

`src/theme.rs` includes `theme.json` at compile time — keep them in sync.
