# Rehearsal: sherpa-demo

Gold: `ai-chat` (streamed Lead + `Window` chrome) with `close-up` / pinned-bottom-bleed framing from `hero-demo` / framing table. Kept kit `Window` 38px caption + traffic lights; restyled to Sherpa dark portrait tokens; story is Comment now → Lead stream → Pause.

Beats: 1 Watching rest · 2 click Comment now · 3 Sending · 4 Lead streams · 5 click Pause · 6 unpause back to Watching, cursor returns to rest · loop ~19s

Captured: still + loop at playground width; reduced-motion poster is the Lead payoff.

Gate (still):
```
film: no-issues-detected; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (loop):
```
film: inconclusive; watch the motion and inspect every image before approval
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Film: contact sheets written to `stageshow/rehearsal/` (gitignored PNGs). Soft notes left standing: status pill width snap on Pause; same-box status/meta copy changes. Intentional: kit titlebar inset asymmetry (traffic lights vs centered title).

## Re-film

```sh
cd stageshow
npm install --include=optional
npm run dev
# then, with the printed URL:
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/still.png --still --gate
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/loop.png --gate
```

Assumptions: Stageshow skill installed globally at `~/.agents/skills/stageshow`; in-repo kit is a copy for the demo host.

Unresolved: none blocking gate.

Not checked: `--width 390` phone crop gate; host `layout.mjs` on the viewer chrome; fresh-eye `review.md` pass by a second person.
