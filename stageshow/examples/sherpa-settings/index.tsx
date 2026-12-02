import { Bar, Roll, Stage, Text, Window, type Act } from '../../kit'
import './settings.css'

// Sherpa Settings — additive example (do not overwrite sherpa-demo).
// Five sections: Replies → Apps → Access → Input → Window.
// Strings match src/settings.rs / src/prefs.rs. Gold: panel-annotation + sherpa-demo.

type Mode = 'explain' | 'answer'
type Interrupt = 'asked' | 'stuck' | 'err'

type S = {
  mode: Mode
  interrupt: Interrupt
  alwaysOnTop: boolean
  pressed: 'answer' | 'stuck' | 'ontop' | null
}

const initial: S = {
  mode: 'explain',
  interrupt: 'asked',
  alwaysOnTop: false,
  pressed: null,
}

const poster: S = {
  mode: 'answer',
  interrupt: 'stuck',
  alwaysOnTop: true,
  pressed: null,
}

const REST = { wide: { x: 460, y: 165 }, compact: { x: 270, y: 185 } }

async function script(a: Act<S>) {
  const rest = REST[a.layout === 'compact' ? 'compact' : 'wide']
  await a.wait(700)
  a.mark('mode')
  await a.click({ at: 'mode-answer', x: 0.88, y: 0.55 })
  a.put({ pressed: 'answer', mode: 'answer' })
  await a.wait(160)
  a.put({ pressed: null })
  await a.wait(650)
  a.mark('interrupt')
  await a.click({ at: 'interrupt-stuck', x: 0.88, y: 0.55 })
  a.put({ pressed: 'stuck', interrupt: 'stuck' })
  await a.wait(160)
  a.put({ pressed: null })
  await a.wait(700)
  a.mark('ontop')
  await a.click({ at: 'always-on-top', x: 0.85, y: 0.55 })
  a.put({ pressed: 'ontop', alwaysOnTop: true })
  await a.wait(160)
  a.put({ pressed: null })
  await a.wait(1100)
  a.put({ mode: 'explain', interrupt: 'asked', alwaysOnTop: false })
  await a.move(rest)
  await a.wait(400)
}

function modeLabel(mode: Mode) {
  return mode === 'explain' ? 'Explain as we go' : 'Just the answer'
}

function interruptLabel(interrupt: Interrupt) {
  if (interrupt === 'asked') return 'Only when asked'
  if (interrupt === 'stuck') return 'Also when stuck'
  return 'Also when I err'
}

export default function SherpaSettings() {
  return (
    <Stage
      width={640}
      height={440}
      compact={{ below: 600, width: 400, height: 320 }}
      theme="dark"
      fidelity="standard"
      initial={initial}
      poster={poster}
      script={script}
      cursor={{ at: REST }}
      className="look-sherpa ss"
    >
      {(s, _rect, layout) => (
        <Window title="Settings" className="ss-win" lights="color">
          <div className="ss-body">
            <Text className="ss-privacy">
              {layout === 'compact'
                ? 'Allowlisted editors only · never when paused.'
                : 'Sherpa only captures allowlisted editors, and never when paused.'}
            </Text>

            <section className="ss-section" data-target="replies">
              <Text className="ss-h">Replies</Text>
              <div className="ss-setting-row">
                <Text className="ss-label">Mode</Text>
                <div className="ss-seg">
                  <span
                    className="ss-seg-btn"
                    data-target="mode-explain"
                    data-cursor="pointer"
                    data-on={s.mode === 'explain' || undefined}
                  >
                    Explain as we go
                  </span>
                  <span
                    className="ss-seg-btn"
                    data-target="mode-answer"
                    data-cursor="pointer"
                    data-on={s.mode === 'answer' || undefined}
                    data-pressed={s.pressed === 'answer' || undefined}
                  >
                    Just the answer
                  </span>
                </div>
              </div>
              <Text className="ss-label">Sherpa speaks up</Text>
              <div className="ss-seg ss-seg--stack">
                <span
                  className="ss-seg-btn"
                  data-target="interrupt-asked"
                  data-cursor="pointer"
                  data-on={s.interrupt === 'asked' || undefined}
                >
                  Only when asked
                </span>
                <span
                  className="ss-seg-btn"
                  data-target="interrupt-stuck"
                  data-cursor="pointer"
                  data-on={s.interrupt === 'stuck' || undefined}
                  data-pressed={s.pressed === 'stuck' || undefined}
                >
                  Also when stuck
                </span>
                <span
                  className="ss-seg-btn"
                  data-target="interrupt-err"
                  data-cursor="pointer"
                  data-on={s.interrupt === 'err' || undefined}
                >
                  Also when I err
                </span>
              </div>
              <Text className="ss-meta">
                <Roll variant="fade">{`${modeLabel(s.mode)} · ${interruptLabel(s.interrupt)}`}</Roll>
              </Text>
            </section>

            <section className="ss-section">
              <Text className="ss-h">Apps</Text>
              <div className="ss-apps">
                <span className="ss-app">Zed</span>
                <span className="ss-app">VS Code</span>
                <span className="ss-app">Cursor</span>
                {layout !== 'compact' && <Bar w={56} h={20} r={6} tone={1} />}
                {layout !== 'compact' && (
                  <span className="ss-chip" data-target="add-frontmost" data-cursor="pointer">
                    Add frontmost app
                  </span>
                )}
              </div>
            </section>

            <div className="ss-quiet-pair">
              <section className="ss-section ss-section--quiet">
                <Text className="ss-h">Access</Text>
                <Bar w="86%" h={7} r={3.5} tone={2} />
              </section>
              <section className="ss-section ss-section--quiet">
                <Text className="ss-h">Input</Text>
                <Text className="ss-meta">Typing for now · voice later</Text>
              </section>
            </div>

            <section className="ss-section" data-target="window">
              <Text className="ss-h">Window</Text>
              <div className="ss-setting-row">
                <Text className="ss-label">Always on top</Text>
                <span
                  className="ss-chip"
                  data-target="always-on-top"
                  data-cursor="pointer"
                  data-on={s.alwaysOnTop || undefined}
                  data-pressed={s.pressed === 'ontop' || undefined}
                >
                  {s.alwaysOnTop ? 'On' : 'Off'}
                </span>
              </div>
              <div className="ss-setting-row">
                <Text className="ss-label">Position</Text>
                <span className="ss-chip ss-chip--quiet">Bottom right</span>
              </div>
            </section>
          </div>
        </Window>
      )}
    </Stage>
  )
}
