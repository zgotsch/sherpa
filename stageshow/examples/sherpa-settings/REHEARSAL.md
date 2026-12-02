# Rehearsal: sherpa-settings

Gold: `panel-annotation` (settings surface) + `sherpa-demo` dark tokens. Additive example folder — does **not** modify `sherpa-demo` (Portrait UX owns variants there).

Beats: Explain as we go → Just the answer · Only when asked → Also when stuck · Always on top On · loop resets.

Captured: still + loop at playground width and `--width 390`; reduced-motion poster; host capture `?capture=sherpa-settings`.

Gate (still wide):
```
film: issues; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```
(layout soft notes only)

Gate (still 390):
```
film: no-issues-detected; still capture only, motion was not judged
rehearsal passed (necessary, not sufficient: references/verify.md and the fresh eye in review.md still stand)
```

Gate (poster / reduced):
```
film: issues; still capture only, motion was not judged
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

Film: contact sheets in `stageshow/rehearsal/settings-*.png` (gitignored). Compact redesign: landscape 400×300 stage, quiet Access/Input + Add-frontmost chip hidden so Replies/Window actions stay inside the crop.

## Re-film

```sh
cd stageshow
npm install --include=optional
npx vite playground --config playground/vite.config.ts --host 127.0.0.1 --port 5188 --strictPort
node scripts/film.mjs "http://127.0.0.1:5188/?capture=sherpa-settings" --out rehearsal/settings-still.png --still --gate
node scripts/film.mjs "http://127.0.0.1:5188/?capture=sherpa-settings" --out rehearsal/settings-still-390.png --still --width 390 --gate
node scripts/film.mjs "http://127.0.0.1:5188/?capture=sherpa-settings" --out rehearsal/settings-poster.png --still --reduced --gate
node scripts/film.mjs "http://127.0.0.1:5188/?capture=sherpa-settings" --out rehearsal/settings-loop.png --gate
node scripts/film.mjs "http://127.0.0.1:5188/?capture=sherpa-settings" --out rehearsal/settings-loop-390.png --width 390 --gate
```

## Review

- Framing: equal top/left gutter; right+bottom bleed of empty chrome; compact landscape redesign.
- Hierarchy: real words on Replies dial, interrupt, Apps names, Window always-on-top; Access/Input quieter.
- Motion: Just the answer → Also when stuck → Always on top; loop resets with cause.
- Copy shared with Rune `src/settings.rs` / `src/prefs.rs`.

Unresolved: none blocking gate. TTS / voice deferred (Input shows typing-for-now only).
