import { Bar, Collapse, Roll, Stage, States, Stream, Text, Window, type Act } from '../../kit'
import './sherpa.css'

// Sherpa portrait companion: Comment now force-speaks a Sherpa note.
// Gold: ai-chat (stream + Window) + close-up framing (chrome in, off the bottom).
// Beats: Watching → click Comment now → Sending → Sherpa streams → Pause → unpause.
// One Pause control only. Titlebar matches the app's fixed 38px caption band.
// Status uses States so the pill keeps the longest label's footprint (no
// width snap on Pause). Meta uses Roll fade so the line never hard-swaps.

const LEAD =
  "That error path swallows the Result — surface it at the call site before the next retry."
const WORDS = LEAD.split(' ').length

type Phase = 'watching' | 'sending' | 'lead'
type S = {
  phase: Phase
  words: number
  paused: boolean
  pressed: 'comment' | 'pause' | null
}

const initial: S = { phase: 'watching', words: 0, paused: false, pressed: null }
const poster: S = { phase: 'lead', words: WORDS, paused: false, pressed: null }

const REST = { wide: { x: 420, y: 168 }, compact: { x: 280, y: 200 } }

async function script(a: Act<S>) {
  const rest = REST[a.layout === 'compact' ? 'compact' : 'wide']
  await a.wait(700)
  a.mark('comment')
  // Aim past the label so the cursor doesn't cover the word.
  await a.click({ at: 'comment-now', x: 0.88, y: 0.55 })
  a.put({ pressed: 'comment', phase: 'sending' })
  await a.wait(160)
  a.put({ pressed: null })
  await a.wait(650)
  a.mark('stream')
  a.put({ phase: 'lead' })
  for (let i = 1; i <= WORDS; i++) {
    a.put({ words: i })
    await a.wait(34)
  }
  await a.wait(1400)
  a.mark('pause')
  await a.click({ at: 'pause', x: 0.88, y: 0.55 })
  a.put({ pressed: 'pause', paused: true, phase: 'watching', words: 0 })
  await a.wait(180)
  a.put({ pressed: null })
  await a.wait(900)
  await a.click({ at: 'pause', x: 0.88, y: 0.55 })
  a.put({ pressed: 'pause', paused: false })
  await a.wait(160)
  a.put({ pressed: null })
  await a.move(rest)
  await a.wait(500)
}

function statusKey(s: S): 'watching' | 'sending' | 'paused' {
  if (s.paused) return 'paused'
  if (s.phase === 'sending') return 'sending'
  return 'watching'
}

function metaLabel(s: S) {
  return s.paused ? 'Paused · no capture or speech' : 'Allowlisted editor focused · capture armed'
}

export default function SherpaDemo() {
  return (
    <Stage
      width={640}
      height={360}
      compact={{ below: 600, width: 358, height: 320 }}
      theme="dark"
      fidelity="standard"
      initial={initial}
      poster={poster}
      script={script}
      cursor={{ at: REST }}
      className="look-sherpa sh"
    >
      {(s) => (
        <Window title="Sherpa" className="sh-win" lights="color">
          <div className="sh-body">
            <div className="sh-intro">
              <Text className="sh-title">Pair coach</Text>
              <Text className="sh-sub">Allowlisted editors only</Text>
            </div>

            <div className="sh-status" data-phase={statusKey(s)}>
              <States
                className="sh-status-states"
                value={statusKey(s)}
                align="center"
                states={{
                  watching: <span className="sh-status-label" data-tone="watching">Watching Zed Preview</span>,
                  sending: <span className="sh-status-label" data-tone="sending">Sending · Zed Preview</span>,
                  paused: <span className="sh-status-label" data-tone="paused">Paused</span>,
                }}
              />
            </div>

            <div className="sh-actions">
              <span
                className="sh-chip"
                data-target="pause"
                data-cursor="pointer"
                data-on={s.paused || undefined}
                data-pressed={s.pressed === 'pause' || undefined}
              >
                Pause
              </span>
              <span
                className="sh-chip sh-chip--accent"
                data-target="comment-now"
                data-cursor="pointer"
                data-pressed={s.pressed === 'comment' || undefined}
              >
                Comment now
              </span>
              <Bar w={72} h={28} r={8} tone={1} />
            </div>

            <div className="sh-lead" data-on={s.phase === 'lead' || undefined}>
              <Text className="sh-lead-kicker">Sherpa</Text>
              <Collapse open={s.phase === 'watching'}>
                <div className="sh-idle">
                  <Bar w="92%" h={8} r={4} tone={2} />
                  <Bar w="78%" h={8} r={4} tone={2} />
                  <Bar w="64%" h={8} r={4} tone={1} />
                </div>
              </Collapse>
              <Collapse open={s.phase === 'sending'}>
                <Text className="sh-sending">Comment now queued…</Text>
              </Collapse>
              <Collapse open={s.phase === 'lead'}>
                <Stream className="sh-stream" text={LEAD} count={s.words} />
              </Collapse>
            </div>

            <div className="sh-meta">
              <Bar w={132} h={7} r={3.5} tone={1} />
              <span className="sh-meta-line">
                <Roll variant="fade">{metaLabel(s)}</Roll>
              </span>
              <Bar w={168} h={7} r={3.5} tone={1} />
              <Bar w={110} h={7} r={3.5} tone={1} />
            </div>
          </div>
        </Window>
      )}
    </Stage>
  )
}
