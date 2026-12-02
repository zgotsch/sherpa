# Rehearsal: sherpa-demo (+ additive portrait states)

Gold: `ai-chat` (streamed reply + `Window` chrome) with `close-up` / pinned-bottom-bleed framing. Kept kit `Window` 38px caption + traffic lights; restyled to Sherpa dark portrait tokens. Story is **Ask Sherpa** (voice path) → Thinking → conversation history + your-place line + attention mark → Pause. Typed composer is on additive `sherpa-thinking`. No Speak/TTS surface. Agent name is only ever **Sherpa**.

Beats: 1 Watching rest · 2 click Ask Sherpa · 3 Thinking · 4 Sherpa note streams with prior place retained · 5 Pause · 6 unpause · 7 fold latest note closed back to idle · loop ~18s

Additive still scenes (same shell/CSS): `sherpa-first-run`, `sherpa-paused`, `sherpa-thinking`, `sherpa-needs-permission`, `sherpa-reference`.

Captured: still + loop at playground width and `--width 390`; reduced-motion poster (Sherpa payoff) at wide; additive stills.

Gate (still wide / 390 / poster): `film: no-issues-detected` → rehearsal passed  
Gate (loop wide / 390): `film: inconclusive` (sampling gaps only) → rehearsal passed  
Additive stills: all `no-issues-detected` → rehearsal passed

Film: contact sheets in `stageshow/rehearsal/` (gitignored). Media copies under Project store `media/portrait-ux-*.png`.

## Re-film

```sh
cd stageshow
npm install --include=optional
node node_modules/vite/bin/vite.js playground --config playground/vite.config.ts --host 127.0.0.1 --port 5179 --strictPort
export CHROME_PATH="$HOME/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"
BASE=http://127.0.0.1:5179
node scripts/film.mjs "$BASE/?capture=sherpa-demo" --out rehearsal/still.png --still --gate
node scripts/film.mjs "$BASE/?capture=sherpa-demo" --out rehearsal/still-390.png --still --width 390 --gate
node scripts/film.mjs "$BASE/?capture=sherpa-demo" --out rehearsal/poster.png --still --reduced --gate
node scripts/film.mjs "$BASE/?capture=sherpa-demo" --out rehearsal/loop.png --gate
node scripts/film.mjs "$BASE/?capture=sherpa-demo" --out rehearsal/loop-390.png --width 390 --gate
```

## Review

- Framing: one gutter, top-left chrome in, bleed right+bottom; compact landscape crop.
- Hierarchy: real words on status, modes, Ask Sherpa, conversation history; Settings chip is a quiet bar.
- Motion: Ask → Thinking → stream; Pause via States; latest note folds closed before loop seam.
- Polish: attention mark uses a fixed attn-slot so place labels share one left edge. TTS deferred to v2.

Assumptions: strings mirrored in `copy.ts` for Rune `ui.rs` / permission hints.

Unresolved: none blocking gate. Always-on-top lives in Settings → Window (removed from portrait).

Not checked: live device touch; a second human reviewer.
