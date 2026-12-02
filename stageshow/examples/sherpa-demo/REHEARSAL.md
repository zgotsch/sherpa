# Rehearsal: sherpa-demo

Gold: `ai-chat` (streamed Sherpa note + `Window` chrome) with `close-up` / pinned-bottom-bleed framing from `hero-demo` / framing table. Kept kit `Window` 38px caption + traffic lights; restyled to Sherpa dark portrait tokens; story is Comment now → Sherpa stream → Pause.

Beats: 1 Watching rest · 2 click Comment now · 3 Sending · 4 Sherpa streams · 5 click Pause · 6 unpause back to Watching, cursor returns to rest · loop ~18s

Captured: still + loop at playground width and `--width 390`; reduced-motion poster (Sherpa payoff) at both widths; `--at pause --slow 6`; host `layout.mjs` on viewer `.pg` and direct `?capture=` at 390.

Gate (still wide):
```
film: no-issues-detected; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (still 390):
```
film: no-issues-detected; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (poster / reduced, wide + 390):
```
film: no-issues-detected; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (loop wide):
```
film: inconclusive; watch the motion and inspect every image before approval
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (loop 390):
```
film: no-issues-detected; watch the motion and inspect every image before approval
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Host layout (viewer `.pg` @ 390, capture `#example` @ 390): `layout: no-issues-detected`.

Film: contact sheets in `stageshow/rehearsal/` (gitignored). Status pill uses `States` (measured stable ~153px watching→paused). Meta line uses `Roll variant="fade"`. Compact crop: equal 20px top/left gutter, bleed right+bottom, landscape visible window. Intentional: kit titlebar inset asymmetry (traffic lights vs centered title).

## Re-film

```sh
cd stageshow
npm install --include=optional
npm run dev
# then, with the printed URL (or direct vite port):
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/still.png --still --gate
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/still-390.png --still --width 390 --gate
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/poster.png --still --reduced --gate
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/loop.png --gate
node scripts/film.mjs "http://stageshow.localhost:1355/?capture=sherpa-demo" --out rehearsal/loop-390.png --width 390 --gate
node scripts/layout.mjs "http://stageshow.localhost:1355/?example=sherpa-demo" --select .pg --width 390 --strict
```

## Review

Fresh-eye pass against `references/review.md` + `verify.md` on `poster.png`, `still-390.png`, `loop.png`, `loop-390.png`, `pause-slow.png`.

- Framing: one gutter, top-left chrome in, bleed right+bottom; compact landscape crop clears the tall-desktop film line. Matches close-up gold intent more than a floating whole window.
- Hierarchy: real words on status, actions, Sherpa; bars only as idle filler and meta filler. Heaviest mark is the Sherpa stream / Comment now path.
- Motion: Comment now press → Sending → stream; Pause holds footprint via States; meta rolls; loop returns to Watching with unpause cause. Wide loop sampling gaps remain inconclusive-only.
- Polish: kit titlebar asymmetry left standing on purpose. No Speak/TTS surface in the demo.

Assumptions: Stageshow skill installed globally at `~/.agents/skills/stageshow`; in-repo kit is a copy for the demo host.

Unresolved: none blocking gate.

Not checked: live device touch; a second human reviewer.
