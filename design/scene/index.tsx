import { Settings as Gear, Pause, ChevronRight, ChevronDown, Check, X, Plus } from 'lucide-react'
import { Stage, Window, Code, Toggle } from '../../stageshow/kit'
import { CODE, CODE_START, EDITOR, FILE, R2_HISTORY, R2_LATEST } from './content'
import './v.css'

// Round 3: built from USER-STORIES.md. Every element carries a data-story attribute; DESIGN-NOTES.md maps them.
// Colour: amber = you (and "needs permission", an action for you), blue = Sherpa. Everything else neutral.
// Dashed key chips label the build's shortcuts (Show line / Dismiss / Allow / hold Right ⌥).
const S0 = {}
const NOOP = async () => {}
const ic = (C: typeof Gear, s = 14) => <C size={s} strokeWidth={1.6} aria-hidden />
const Kbd = ({ k }: { k: string }) => <kbd className="p-kbd">{k}</kbd>
const Legend = () => <p className="p-legend">Dashed keys label the build shortcuts.</p>

const PLACE = 'Day 7 · part 2, J as joker'
const PTT = 'Right ⌥' // build default push_to_talk_key is "Right Option"
const LADDER = ['Only when I ask', 'Also when I seem stuck', 'Also when I make a mistake']
const STATES = [
  { k: 'idle', label: 'Idle', hint: 'No allowed editor in front. Nothing is captured.' },
  { k: 'watching', label: `Watching ${EDITOR}`, hint: 'Looking at day07.ml' },
  { k: 'thinking', label: 'Thinking', hint: 'Reading your last change' },
  { k: 'listening', label: 'Listening', hint: 'Right ⌥ held. On-device hold-to-talk.' },
  { k: 'paused', label: 'Paused', hint: 'No capture, network or comments' },
  { k: 'permission', label: 'Needs Screen Recording', hint: 'Turn on Sherpa in Screen Recording' },
  { k: 'mismatch', label: 'Fix Screen Recording', hint: 'On, but not working. Toggle off, then on.' },
]

// Status marks: one family of dots for activity, the pause glyph for paused (same glyph as the Pause control),
// bars for a live microphone, and an amber ! for the two blocked states.
function Mark({ k }: { k: string }) {
  return (
    <svg className="p-mark" data-k={k} width="14" height="14" viewBox="0 0 14 14" fill="none" aria-hidden>
      {k === 'idle' && <circle cx="7" cy="7" r="3.25" stroke="currentColor" strokeWidth="1.4" />}
      {k === 'watching' && <circle cx="7" cy="7" r="3.5" fill="currentColor" />}
      {k === 'thinking' && (<><circle cx="7" cy="7" r="3" fill="currentColor" /><circle cx="7" cy="7" r="5.6" stroke="var(--sherpa-ring)" strokeWidth="1.2" /></>)}
      {k === 'listening' && <path d="M3.5 6v2M7 3.5v7M10.5 5v4" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />}
      {k === 'paused' && <path d="M5.2 3.8v6.4M8.8 3.8v6.4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />}
      {(k === 'permission' || k === 'mismatch') && (<><circle cx="7" cy="7" r="5.6" fill="currentColor" /><path d="M7 4.2v3.1M7 9.5v.1" stroke="var(--bg)" strokeWidth="1.5" strokeLinecap="round" /></>)}
    </svg>
  )
}

type Mode = 'default' | 'edit' | 'applied' | 'listening' | 'show'
function Portrait({ mode = 'default' }: { mode?: Mode }) {
  const earlier = R2_HISTORY.slice(0, -1)
  const shown = mode === 'edit' || mode === 'applied' ? [R2_HISTORY[3], R2_HISTORY[4]] : earlier.slice(-3)
  const hidden = earlier.length - shown.length
  const state = mode === 'listening' ? 'listening' : 'watching'
  const label = STATES.find((x) => x.k === state)!.label
  return (
    <Window title="Sherpa" className="p-win" toolbar={
      <span className="p-tools" data-story="2,8,1">
        <span className="p-status" data-k={state} data-story="2"><Mark k={state} />{label}</span>
        <button aria-label="Pause" data-story="8">{ic(Pause, 13)}</button>
        <button aria-label="Settings" data-story="1,7,11">{ic(Gear, 13)}</button>
      </span>}>
      <div className="p-portrait" data-mode={mode}>
        <div className="p-place" data-story="6"><span className="p-placelabel">Your place</span><span className="p-placetext">{PLACE}</span></div>
        <div className="p-thread" data-story="10">
          <button className="p-row p-earlier" data-story="10"><span className="p-chev">{ic(ChevronRight, 12)}</span>{hidden} earlier</button>
          {shown.map((e) => (
            <div key={e.id} className="p-row" data-who={e.who}><span className="p-who">{e.who === 'you' ? 'You' : 'Sherpa'}</span><span className="p-etext">{e.text}</span></div>
          ))}
          {(mode === 'edit' || mode === 'applied') && <div className="p-row" data-who="you"><span className="p-who">You</span><span className="p-etext">Can you fix that?</span></div>}
          <div className="p-open" data-story={mode === 'edit' || mode === 'applied' ? '9' : '4,5'}>
            {mode === 'edit' ? (
              <>
                <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><span className="p-tag" data-story="9">Edit request</span><span className="p-ref">{R2_LATEST.ref}</span></div>
                <p className="p-body">Change the branch to return compare s1 s2 so List.sort gets an int. This edits line 8 only.</p>
                <div className="p-diff" data-story="9">
                  <div className="p-del"><span>−</span><code>if s1 &lt;&gt; s2 then b1</code></div>
                  <div className="p-add"><span>+</span><code>if s1 &lt;&gt; s2 then compare s1 s2</code></div>
                </div>
                <div className="p-acts" data-story="9,5">
                  <button className="p-allow">Allow<Kbd k="⌘↵" /></button>
                  <button className="p-act">Decline<Kbd k="esc" /></button>
                  <button className="p-act p-right">Show line</button>
                </div>
              </>
            ) : mode === 'applied' ? (
              <>
                <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><span className="p-tag" data-story="9">Applied</span><span className="p-ref">{R2_LATEST.ref}</span></div>
                <p className="p-body" data-story="9">Applied to line 8</p>
                <div className="p-acts" data-story="9">
                  <button className="p-act">Undo</button>
                </div>
              </>
            ) : (
              <>
                <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><button className="p-tag p-tagbtn" data-story="4,7">Mistake {ic(ChevronDown, 10)}</button><span className="p-ref" data-story="5">{R2_LATEST.ref}</span></div>
                <p className="p-body" data-story="4">{R2_LATEST.text}</p>
                <div className="p-acts" data-story="5">
                  <button className="p-act">Show line<Kbd k="↵" /></button>
                  {mode === 'show' && <button className="p-act">Back to Ln 13</button>}
                  <button className="p-act">Dismiss<Kbd k="esc" /></button>
                </div>
                {mode === 'show' && (
                  <p className="p-jumped" data-story="5">Cursor moved to line 8 (was line 13)</p>
                )}
              </>
            )}
          </div>
        </div>
        {mode === 'listening' ? (
          <div className="p-composer p-listening" data-story="3">
            <span className="p-wave" aria-hidden><Mark k="listening" /></span>
            <span className="p-heard">Sort by a custom comparison</span>
            <span className="p-hold">Release to send</span>
          </div>
        ) : (
          <div className="p-composer" data-story="3"><span className="p-ph">Ask Sherpa</span><span className="p-hold">Hold <Kbd k={PTT} /> to talk</span></div>
        )}
      </div>
    </Window>
  )
}

function Ring() {
  const lines = CODE
  return (
    <div className="r-scene">
      <Window title={`${FILE} — ${EDITOR}`} className="p-win r-editor">
        <div className="r-code" data-story="5"><Code lines={lines} start={CODE_START} /></div>
        <div className="r-statusbar" data-story="5"><span>Ln 8, Col 20</span><span className="r-jump">moved from Ln 13</span><span className="r-lang">OCaml</span></div>
      </Window>
      <div className="r-tether" />
      <div className="r-note" data-story="4,5,7">
        <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><button className="p-tag p-tagbtn" data-open data-story="4,7">Mistake {ic(ChevronDown, 10)}</button><span className="p-ref">{R2_LATEST.ref}</span></div>
        <p className="p-body">{R2_LATEST.text}</p>
        <div className="p-acts" data-story="5">
          <button className="p-act p-done">{ic(Check, 12)}Show line<Kbd k="↵" /></button>
          <button className="p-act">Dismiss<Kbd k="esc" /></button>
          </div>
        <p className="p-jumped" data-story="5">{ic(Check, 11)}Ring shown and cursor moved to line 8 (was line 13)</p>
      </div>
      <div className="r-menu" role="menu" data-story="7">
        <div className="r-menutitle">Sherpa speaks up</div>
        {LADDER.map((t, i) => <div key={t} className="r-item" data-on={i === 2 || undefined}><span className="r-check">{i === 2 && ic(Check, 12)}</span>{t}</div>)}
      </div>
    </div>
  )
}

function Status() {
  return (
    <div className="st-list" data-story="1,2,8">
      {STATES.map((s) => (
        <div key={s.k} className="st-row" data-k={s.k}>
          <div className="st-main"><Mark k={s.k} /><span className="st-label">{s.label}</span><span className="st-hint">{s.hint}</span></div>
          {(s.k === 'permission' || s.k === 'mismatch') && (
            <div className="st-acts" data-story="1"><button className="p-act">Open System Settings</button><button className="p-act">Recheck</button></div>
          )}
        </div>
      ))}
    </div>
  )
}

// ---- Settings (r1 structure: sidebar with five sections), r3 tokens, peer copy
const NAV = ['Replies', 'Apps', 'Access', 'Input', 'Window']
function Sidebar({ on }: { on: string }) {
  return (
    <div className="g-side" data-story="1,7,11">
      {NAV.map((n) => <div key={n} className="g-nav" data-on={n === on || undefined}>{n}{n === 'Access' && <span className="g-badge" aria-label="Needs attention" />}</div>)}
      <p className="g-privacy" data-story="1,8">Sherpa only captures allowed editors, and never while paused.</p>
    </div>
  )
}
function Row({ label, help, story, children }: { label: string; help?: string; story?: string; children?: React.ReactNode }) {
  return (<div className="g-row" data-story={story}><div className="g-l"><span>{label}</span>{help && <span className="g-help">{help}</span>}</div><div className="g-c">{children}</div></div>)
}
const Seg = ({ items, on }: { items: string[]; on: number }) => <span className="g-seg">{items.map((x, i) => <span key={x} data-on={i === on || undefined}>{x}</span>)}</span>
const Pane = ({ on, h = 240, children }: { on: string; h?: number; children: React.ReactNode }) => (
  <Window title="Sherpa Settings" className="p-win g-win" sidebar={<Sidebar on={on} />} sidebarWidth={168}>
    <div className="g-pane" style={{ height: h }}>{children}</div>
  </Window>
)
const APPS = ['VS Code', 'VS Code Insiders', 'Zed', 'Zed Preview', 'Cursor / Grok Build', 'Cursor']

const Replies = () => (
  // Approved content height ~250; window chrome is fixed at SETTINGS_SIZE 672×420.
  <Pane on="Replies" h={250}>
    <Row
      label="Mode"
      help="Explain as we go adds context when you're in unfamiliar code. Just the answer stays brief."
      story="11"
    >
      <Seg items={['Explain as we go', 'Just the answer']} on={0} />
    </Row>
    <div className="g-group" data-story="7">
      <div className="g-gtitle">Sherpa speaks up</div>
      {LADDER.map((t, i) => <div key={t} className="g-radio" data-on={i === 2 || undefined}><span className="g-dot" />{t}</div>)}
      <p className="g-help g-note">Each level includes the ones above. Ask Sherpa always works.</p>
    </div>
  </Pane>
)
const Apps = () => (
  <Pane on="Apps" h={300}>
    <p className="g-help g-lead" data-story="1,8">Sherpa only watches these, and only while one is in front.</p>
    <div className="g-list" data-story="1">{APPS.map((a) => <div key={a} className="g-app">{a}<button aria-label={`Remove ${a}`}>{ic(X, 12)}</button></div>)}</div>
    <div className="g-btns" data-story="1"><button className="p-act">{ic(Plus, 12)}Add frontmost app</button><button className="p-act">Reset to the six editors</button></div>
  </Pane>
)
const Access = () => (
  // Accessibility added with Show line (hands/ears PR1); amber when off.
  <Pane on="Access" h={280}>
    <Row label="OpenAI API key" help="Saved to Keychain. Never logged." story="1"><span className="g-mono">sk-…</span><button className="p-act">Replace</button><button className="p-act">Clear</button></Row>
    <Row label="Screen Recording" story="1,2"><span className="g-ok">{ic(Check, 12)}Allowed</span><button className="p-act">Recheck</button></Row>
    <Row label="Accessibility" help="Needed for Show line." story="5"><span className="g-ok">{ic(Check, 12)}Allowed</span><button className="p-act">Open System Settings</button><button className="p-act">Recheck</button></Row>
    <Row label="Microphone" help="Needed for hold to talk." story="1,3"><span className="g-warn"><Mark k="permission" />Not allowed</span><button className="p-act">Open System Settings</button></Row>
    <p className="g-tip" data-story="1">Privacy &amp; Security › Microphone › turn on Sherpa</p>
  </Pane>
)
const AccessMismatch = () => (
  // Settings-on / capture-off: wire the existing reset steps, including quit and reopen.
  <Pane on="Access" h={308}>
    <Row label="OpenAI API key" help="Saved to Keychain. Never logged." story="1"><span className="g-mono">sk-…</span><button className="p-act">Replace</button><button className="p-act">Clear</button></Row>
    <Row label="Screen Recording" story="1,2"><span className="g-warn"><Mark k="permission" />Screen Recording needs a reset</span><button className="p-act">Recheck</button></Row>
    <p className="g-tip" style={{ color: 'var(--you)' }} data-story="1,2">Turn Sherpa off and on in Screen Recording. Quit and reopen Sherpa, then Recheck.</p>
    <Row label="Accessibility" help="Needed for Show line." story="5"><span className="g-ok">{ic(Check, 12)}Allowed</span><button className="p-act">Open System Settings</button><button className="p-act">Recheck</button></Row>
    <Row label="Microphone" help="Needed for hold to talk." story="1,3"><span className="g-warn"><Mark k="permission" />Not allowed</span><button className="p-act">Open System Settings</button></Row>
    <p className="g-tip" data-story="1">Privacy &amp; Security › Microphone › turn on Sherpa</p>
  </Pane>
)
const AccessAxOff = () => (
  // Amber Accessibility-off Access state (Show line cannot jump).
  <Pane on="Access" h={308}>
    <Row label="OpenAI API key" help="Saved to Keychain. Never logged." story="1"><span className="g-mono">sk-…</span><button className="p-act">Replace</button><button className="p-act">Clear</button></Row>
    <Row label="Screen Recording" story="1,2"><span className="g-ok">{ic(Check, 12)}Allowed</span><button className="p-act">Recheck</button></Row>
    <Row label="Accessibility" help="Needed for Show line." story="5"><span className="g-warn"><Mark k="permission" />Accessibility: off</span><button className="p-act">Open System Settings</button><button className="p-act">Recheck</button></Row>
    <p className="g-tip" style={{ color: 'var(--you)' }} data-story="5">Privacy &amp; Security › Accessibility › turn on Sherpa, then Recheck. Needed for Show line.</p>
    <Row label="Microphone" help="Needed for hold to talk." story="1,3"><span className="g-warn"><Mark k="permission" />Not allowed</span><button className="p-act">Open System Settings</button></Row>
    <p className="g-tip" data-story="1">Privacy &amp; Security › Microphone › turn on Sherpa</p>
  </Pane>
)
const Input = () => (
  <Pane on="Input" h={226}>
    <Row label="Talk to Sherpa" help="Typing always works." story="3"><Seg items={['Voice + typing', 'Typing only']} on={0} /></Row>
    <Row label="Hold to talk" help="On-device. Stays on this Mac." story="3"><Kbd k={PTT} /></Row>
  </Pane>
)
const WindowPane = () => (
  // Appearance is real UI under Window (legitimate mock update vs older Window-only still).
  <Pane on="Window" h={260}>
    <Row label="Always on top" story="2"><Toggle on /></Row>
    <Row label="Position" story="2"><span className="g-pos">{['Bottom right', 'Bottom left', 'Top right', 'Top left'].map((x, i) => <span key={x} data-on={i === 0 || undefined}>{x}</span>)}</span></Row>
    <Row label="Appearance" help="Dark, Light, or follow macOS." story="2"><Seg items={['Dark', 'Light', 'System']} on={2} /></Row>
  </Pane>
)

const mk = (theme: 'dark' | 'light') => ({ theme, initial: S0, script: NOOP, play: 'once' as const, className: 'p3' })
export default function R3() {
  return (
    <div className="p3root">
      <section id="portrait" data-still="portrait"><Stage {...mk('dark')} width={420} height={430}>{() => <><Portrait /><Legend /></>}</Stage></section>
      <section id="portrait-light" data-still="portrait-light"><Stage {...mk('light')} width={420} height={430}>{() => <><Portrait /><Legend /></>}</Stage></section>
      <section id="portrait-edit" data-still="portrait-edit"><Stage {...mk('dark')} width={420} height={488}>{() => <><Portrait mode="edit" /><Legend /></>}</Stage></section>
      <section id="portrait-applied" data-still="portrait-applied"><Stage {...mk('dark')} width={420} height={430}>{() => <><Portrait mode="applied" /><Legend /></>}</Stage></section>
      <section id="portrait-listening" data-still="portrait-listening"><Stage {...mk('dark')} width={420} height={430}>{() => <><Portrait mode="listening" /><Legend /></>}</Stage></section>
      <section id="portrait-show" data-still="portrait-show"><Stage {...mk('dark')} width={420} height={460}>{() => <><Portrait mode="show" /><Legend /></>}</Stage></section>
      <section id="ring" data-still="ring"><Stage {...mk('dark')} width={900} height={376}>{() => <><Ring /><Legend /></>}</Stage></section>
      <section id="status" data-still="status"><Stage {...mk('dark')} width={520} height={380}>{() => <Status />}</Stage></section>
      {/* Stage pad 24+24 around fixed 672×420 SETTINGS_SIZE window. */}
      <section id="settings" data-still="settings"><Stage {...mk('dark')} width={720} height={490}>{() => <Replies />}</Stage></section>
      <section id="settings-apps" data-still="settings-apps"><Stage {...mk('dark')} width={720} height={490}>{() => <Apps />}</Stage></section>
      <section id="settings-access" data-still="settings-access"><Stage {...mk('dark')} width={720} height={490}>{() => <Access />}</Stage></section>
      <section id="settings-access-ax-off" data-still="settings-access-ax-off"><Stage {...mk('dark')} width={720} height={490}>{() => <AccessAxOff />}</Stage></section>
      <section id="settings-access-mismatch" data-still="settings-access-mismatch"><Stage {...mk('dark')} width={720} height={490}>{() => <AccessMismatch />}</Stage></section>
      <section id="settings-input" data-still="settings-input"><Stage {...mk('dark')} width={720} height={490}>{() => <><Input /><Legend /></>}</Stage></section>
      <section id="settings-window" data-still="settings-window"><Stage {...mk('dark')} width={720} height={490}>{() => <WindowPane />}</Stage></section>
    </div>
  )
}
