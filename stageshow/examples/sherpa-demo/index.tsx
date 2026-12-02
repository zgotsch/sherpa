import { Collapse, Stage, Stream, Text, type Act } from '../../kit'
import {
  ASK_QUEUED,
  IDLE_COPY,
  PRIOR_NOTE,
  PRIOR_PLACE,
  SHERPA_NOTE,
  SHERPA_PLACE,
} from './copy'
import { SherpaShell, type Mode, type StatusTone } from './shell'

// Sherpa portrait: Ask Sherpa (voice path) → Thinking → Sherpa history with place.
// Typed composer lives on additive sherpa-thinking still. No Speak/TTS surface.
// Gold: ai-chat + close-up framing. One Pause control.
// Beats: Watching → Ask → Thinking → Sherpa note+attention → Pause → unpause → idle.

const WORDS = SHERPA_NOTE.split(' ').length

type Phase = 'idle' | 'thinking' | 'reply'
type S = {
  phase: Phase
  words: number
  paused: boolean
  mode: Mode
  showPrior: boolean
  showLatest: boolean
  pressed: 'ask' | 'pause' | null
}

const initial: S = {
  phase: 'idle',
  words: 0,
  paused: false,
  mode: 'teaching',
  showPrior: true,
  showLatest: false,
  pressed: null,
}

const poster: S = {
  phase: 'reply',
  words: WORDS,
  paused: false,
  mode: 'teaching',
  showPrior: true,
  showLatest: true,
  pressed: null,
}

const REST = { wide: { x: 420, y: 168 }, compact: { x: 280, y: 200 } }

async function script(a: Act<S>) {
  const rest = REST[a.layout === 'compact' ? 'compact' : 'wide']
  await a.wait(600)
  a.mark('ask')
  await a.click({ at: 'ask-sherpa', x: 0.88, y: 0.55 })
  a.put({ pressed: 'ask', phase: 'thinking' })
  await a.wait(160)
  a.put({ pressed: null })
  await a.wait(750)
  a.mark('stream')
  a.put({ phase: 'reply', showLatest: true, words: 0 })
  for (let i = 1; i <= WORDS; i++) {
    a.put({ words: i })
    await a.wait(32)
  }
  await a.wait(1200)
  a.mark('pause')
  await a.click({ at: 'pause', x: 0.88, y: 0.55 })
  a.put({ pressed: 'pause', paused: true })
  await a.wait(180)
  a.put({ pressed: null })
  await a.wait(850)
  await a.click({ at: 'pause', x: 0.88, y: 0.55 })
  a.put({ pressed: 'pause', paused: false })
  await a.wait(160)
  a.put({ pressed: null })
  a.put({ showLatest: false, phase: 'idle', words: 0 })
  await a.wait(520)
  await a.move(rest)
  await a.wait(400)
}

function statusKey(s: S): StatusTone {
  if (s.paused) return 'paused'
  if (s.phase === 'thinking') return 'thinking'
  return 'watching'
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
        <SherpaShell
          yourPlace="auth.rs"
          status={statusKey(s)}
          paused={s.paused}
          mode={s.mode}
          pressed={s.pressed}
          historyBody={
            <>
              <Collapse open={s.phase === 'idle' && !s.showLatest && !s.paused}>
                <Text className="sh-idle-copy">{IDLE_COPY}</Text>
              </Collapse>
              <Collapse open={s.paused && !s.showLatest}>
                <Text className="sh-sending">Paused — no capture or asks.</Text>
              </Collapse>
              <Collapse open={s.phase === 'thinking'}>
                <Text className="sh-sending">{ASK_QUEUED}</Text>
              </Collapse>
              <Collapse open={s.showPrior && (s.showLatest || s.phase !== 'idle' || s.paused)}>
                <div className="sh-history-entry">
                  <div className="sh-history-place">
                    <span className="sh-attn-slot" />
                    <Text className="sh-history-place-text">{PRIOR_PLACE}</Text>
                  </div>
                  <Text className="sh-history-text">{PRIOR_NOTE}</Text>
                </div>
              </Collapse>
              <Collapse open={s.showLatest} reveal="drop" from="below">
                <div className="sh-history-entry" data-attention>
                  <div className="sh-history-place">
                    <span className="sh-attn-slot">
                      <span className="sh-attn" />
                    </span>
                    <Text className="sh-history-place-text">{SHERPA_PLACE}</Text>
                  </div>
                  <Stream className="sh-history-text sh-stream" text={SHERPA_NOTE} count={s.words} />
                </div>
              </Collapse>
            </>
          }
        />
      )}
    </Stage>
  )
}
