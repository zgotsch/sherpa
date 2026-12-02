import { Bar, Collapse, Stage, Stream, Text, Window, type Act } from '../../kit'
import './sherpa.css'

// Sherpa portrait companion: Comment now force-speaks a Lead note.
// Gold: ai-chat (stream + Window) + close-up framing (chrome in, off the bottom).
// Beats: Watching → click Comment now → Sending → Lead streams → Pause → unpause.
// One Pause control only. Titlebar matches the app's fixed 38px caption band.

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

const REST = { x: 420, y: 168 }

async function script(a: Act<S>) {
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
  await a.move(REST)
  await a.wait(500)
}

function statusLabel(s: S) {
  if (s.paused) return 'Paused'
  if (s.phase === 'sending') return 'Sending · Zed Preview'
  return 'Watching Zed Preview'
}

export default function SherpaDemo() {
  return (
    <Stage
      width={640}
      height={360}
      compact={{ below: 600, width: 358, height: 420 }}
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

            <div className="sh-status" data-phase={s.paused ? 'paused' : s.phase} data-snap>
              <Text className="sh-status-label">{statusLabel(s)}</Text>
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
              <Text className="sh-lead-kicker">Lead</Text>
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
              <Text className="sh-meta-line">
                {s.paused ? 'Paused · no capture or speech' : 'Allowlisted editor focused · capture armed'}
              </Text>
              <Bar w={168} h={7} r={3.5} tone={1} />
              <Bar w={110} h={7} r={3.5} tone={1} />
            </div>
          </div>
        </Window>
      )}
    </Stage>
  )
}
