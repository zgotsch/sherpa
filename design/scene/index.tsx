import { Settings as Gear, Pause, Play, ChevronRight, ChevronDown, Check, X, Plus, CircleAlert } from 'lucide-react'
import { Stage, Window, Code, Toggle } from '../../stageshow/kit'
import { CODE, CODE_START, EDITOR, FILE, R2_HISTORY, R2_LATEST } from './content'
import './v.css'

// Round 1 P1: settled copy and layout. Every element keeps a data-story attribute.
// Colour: amber = you, indigo = Sherpa, red = blocking OS hook the app cannot run without.
// Shortcut chips label the global chords: Show line ⌘⌥L, Dismiss/Decline ⌘⌥., Allow ⌘↵.
const S0 = {}
const NOOP = async () => {}
const ic = (C: typeof Gear, s = 14) => <C size={s} strokeWidth={1.6} aria-hidden />
const Kbd = ({ k }: { k: string }) => <kbd className="p-kbd">{k}</kbd>

const PLACE = 'Day 7 · part 2, J as joker'
const PTT = 'Right ⌥'
const SHOW_LINE = '⌘⌥L'
const DISMISS = '⌘⌥.'
const ALLOW = '⌘↵'
const LADDER = ['Only when I ask', 'Also when I seem stuck', 'Also when I make a mistake']
const STATES = [
  { k: 'idle', label: 'Idle', hint: 'No allowed editor focused. Nothing is captured.' },
  { k: 'watching', label: `Watching ${EDITOR}`, hint: 'Looking at day07.ml' },
  { k: 'thinking', label: 'Thinking', hint: 'Reading your last change' },
  { k: 'listening', label: 'Listening', hint: 'Right ⌥ held. On-device. Release to send.' },
  { k: 'paused', label: 'Paused', hint: 'No capture, network, or comments' },
  { k: 'permission', label: 'Needs Screen Recording', hint: 'Turn on Sherpa in Screen Recording' },
  { k: 'mismatch', label: 'Fix Screen Recording', hint: 'On, but not working. Toggle off, then on.' },
]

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

type Mode = 'default' | 'edit' | 'applied' | 'listening' | 'show' | 'paused' | 'missing-key' | 'network' | 'capture' | 'expanded' | 'debug' | 'os-hook' | 'screen-recording'
function Portrait({ mode = 'default' }: { mode?: Mode }) {
  const earlier = R2_HISTORY.slice(0, -1)
  const expanded = mode === 'expanded'
  const shown = expanded
    ? earlier
    : mode === 'edit' || mode === 'applied' ? [R2_HISTORY[3], R2_HISTORY[4]] : earlier.slice(-3)
  const hidden = earlier.length - shown.length
  const paused = mode === 'paused'
  const state = mode === 'listening' ? 'listening' : paused ? 'paused' : 'watching'
  const label = STATES.find((x) => x.k === state)!.label
  const notice =
    mode === 'missing-key' ? 'Add an API key in Settings → Apps & Access.'
    : mode === 'network' ? "Couldn't reach OpenAI. Ask Sherpa again."
    : mode === 'capture' ? "Couldn't capture the editor window."
    : null
  return (
    <Window title="Sherpa" className="p-win" lightsSize="large" toolbar={
      <span className="p-tools" data-story="2,8,1">
        <span className="p-status" data-k={state} data-story="2"><Mark k={state} />{label}</span>
        <button aria-label={paused ? 'Resume' : 'Pause'} data-story="8">{paused ? ic(Play, 13) : ic(Pause, 13)}</button>
        <button aria-label="Settings" data-story="1,7,11">{ic(Gear, 13)}</button>
      </span>}>
      <div className="p-portrait" data-mode={mode}>
        {(mode === 'os-hook' || mode === 'screen-recording') && (
          <div className="p-hook" data-story="1" role="alert">
            <div className="p-hook-row">
              <CircleAlert className="p-hook-icon" size={13} strokeWidth={1.75} aria-hidden />
              <p className="p-hook-copy">{mode === 'screen-recording'
                ? 'Turn on Screen Recording for Sherpa in System Settings → Privacy & Security, then tap Recheck.'
                : 'Turn on Input Monitoring for Sherpa in System Settings → Privacy & Security.'}</p>
            </div>
            <div className="p-hook-acts"><button className="p-act">Open System Settings</button></div>
          </div>
        )}
        <div className="p-place" data-story="6">
          <span className="p-placetext">{PLACE}</span>
        </div>
        <div className="p-thread" data-story="10">
          {expanded ? (
            <button className="p-row p-earlier" data-story="10"><span className="p-chev">{ic(ChevronDown, 12)}</span>Show less</button>
          ) : hidden > 0 ? (
            <button className="p-row p-earlier" data-story="10"><span className="p-chev">{ic(ChevronRight, 12)}</span>{hidden} earlier</button>
          ) : null}
          {shown.map((e) => (
            <div key={e.id} className="p-row" data-who={e.who}><span className="p-who">{e.who === 'you' ? 'You' : 'Sherpa'}</span><span className="p-etext">{e.text}</span></div>
          ))}
          {(mode === 'edit' || mode === 'applied') && <div className="p-row" data-who="you"><span className="p-who">You</span><span className="p-etext">Can you fix that?</span></div>}
          {notice && <p className="p-notice" data-story="1">{notice}</p>}
          {(mode === 'default' || mode === 'expanded' || mode === 'edit' || mode === 'applied' || mode === 'listening' || mode === 'show' || mode === 'paused' || mode === 'debug' || mode === 'os-hook' || mode === 'screen-recording') && (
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
                  <button className="p-allow">Allow<Kbd k={ALLOW} /></button>
                  <button className="p-act">Decline<Kbd k={DISMISS} /></button>
                  <button className="p-act p-right">Show line<Kbd k={SHOW_LINE} /></button>
                </div>
              </>
            ) : mode === 'applied' ? (
              <>
                <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><span className="p-tag" data-story="9">Applied</span><span className="p-ref">{R2_LATEST.ref}</span></div>
                <div className="p-diff" data-story="9">
                  <div className="p-del"><span>−</span><code>if s1 &lt;&gt; s2 then b1</code></div>
                  <div className="p-add"><span>+</span><code>if s1 &lt;&gt; s2 then compare s1 s2</code></div>
                </div>
                <div className="p-acts" data-story="9">
                  <button className="p-act">Undo</button>
                </div>
              </>
            ) : (
              <>
                <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><span className="p-tag" data-story="4,7">Mistake</span><span className="p-ref" data-story="5">{R2_LATEST.ref}</span></div>
                <p className="p-body" data-story="4">{R2_LATEST.text}</p>
                <div className="p-acts" data-story="5">
                  <button className="p-act">Show line<Kbd k={SHOW_LINE} /></button>
                  {mode === 'show' && <button className="p-act">Back to Ln 13</button>}
                  <button className="p-act">Dismiss<Kbd k={DISMISS} /></button>
                </div>
              </>
            )}
          </div>
          )}
        </div>
        {mode === 'debug' && (
          <div className="p-debug" data-story="debug">
            <button className="p-debug-h" aria-label="Hide debug"><span className="p-chev">{ic(ChevronDown, 12)}</span>Debug</button>
            <div className="p-debug-row"><span>Focused</span><span>Zed · watched</span></div>
            <div className="p-debug-row"><span>Interrupt</span><span>Also when I seem stuck</span></div>
            <div className="p-debug-row"><span>Events</span><span>24 in · batch 8</span></div>
            <div className="p-debug-row"><span>Window</span><span>stall</span></div>
            <div className="p-debug-row"><span>Gate</span><span>none</span></div>
            <div className="p-debug-row"><span>Judge</span><span>stayed quiet · reading · 14:02:11</span></div>
          </div>
        )}
        {mode === 'listening' ? (
          <div className="p-composer p-listening" data-story="3">
            <span className="p-heard">a custom comparison</span>
            <span className="p-hold">Release to send · esc cancels</span>
          </div>
        ) : paused ? (
          <div className="p-composer p-paused" data-story="3"><span className="p-ph">Paused</span></div>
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
        <div className="p-meta"><span className="p-who p-who-s">Sherpa</span><span className="p-tag" data-story="4,7">Mistake</span><span className="p-ref">{R2_LATEST.ref}</span></div>
        <p className="p-body">{R2_LATEST.text}</p>
        <div className="p-acts" data-story="5">
          <button className="p-act p-done">{ic(Check, 12)}Show line<Kbd k={SHOW_LINE} /></button>
          <button className="p-act">Dismiss<Kbd k={DISMISS} /></button>
          </div>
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
            <div className="st-acts" data-story="1"><button className="p-act">Open System Settings</button></div>
          )}
        </div>
      ))}
    </div>
  )
}

const NAV = ['Replies', 'Apps & Access', 'General']
function Sidebar({ on }: { on: string }) {
  return (
    <div className="g-side" data-story="1,7,11">
      {NAV.map((n) => <div key={n} className="g-nav" data-on={n === on || undefined}>{n}{n === 'Apps & Access' && <span className="g-badge" aria-label="Needs attention" />}</div>)}
      <p className="g-privacy" data-story="1,8">Sherpa only captures allowed editors, and never while paused.</p>
    </div>
  )
}
function Row({ label, help, story, children }: { label: string; help?: string; story?: string; children?: React.ReactNode }) {
  return (<div className="g-row" data-story={story}><div className="g-l"><span>{label}</span>{help && <span className="g-help">{help}</span>}</div><div className="g-c">{children}</div></div>)
}
const Seg = ({ items, on }: { items: string[]; on: number }) => <span className="g-seg">{items.map((x, i) => <span key={x} data-on={i === on || undefined}>{x}</span>)}</span>
const Pane = ({ on, children }: { on: string; children: React.ReactNode }) => (
  <Window title="Sherpa Settings" className="p-win g-win" sidebar={<Sidebar on={on} />} sidebarWidth={168}>
    <div className="g-pane">{children}</div>
  </Window>
)
const APPS = ['VS Code', 'VS Code Insiders', 'Zed', 'Zed Preview', 'Cursor / Grok Build', 'Cursor']

const Replies = () => (
  <Pane on="Replies">
    <Row label="Mode" story="11">
      <Seg items={['Explain as we go', 'Just the answer']} on={0} />
    </Row>
    <div className="g-group" data-story="7">
      <div className="g-gtitle">Sherpa speaks up</div>
      {LADDER.map((t, i) => <div key={t} className="g-radio" data-on={i === 2 || undefined}><span className="g-dot" />{t}</div>)}
      <p className="g-help g-note">Each level includes the ones above. Ask Sherpa always works.</p>
    </div>
  </Pane>
)
const AppsAccess = ({ variant = 'default' }: { variant?: 'default' | 'ax-off' | 'mismatch' }) => (
  <Pane on="Apps & Access">
    <p className="g-help g-lead" data-story="1,8">Sherpa only watches these, and only while one is focused.</p>
    <div className="g-list" data-story="1">{APPS.map((a) => <div key={a} className="g-app">{a}<button aria-label={`Remove ${a}`}>{ic(X, 12)}</button></div>)}</div>
    <div className="g-btns" data-story="1"><button className="p-act">{ic(Plus, 12)}Add focused app</button></div>
    <Row label="OpenAI API key" help="Saved to Keychain." story="1"><span className="g-mono">sk-…</span><button className="p-act">Replace</button><button className="p-act">Clear</button></Row>
    {variant === 'mismatch' ? (
      <>
        <Row label="Screen Recording" story="1,2"><span className="g-warn"><Mark k="permission" />Needs a reset</span><button className="p-act">Recheck</button></Row>
        <p className="g-tip" style={{ color: 'var(--you)' }} data-story="1,2">Turn Sherpa off and on in Screen Recording. Quit and reopen Sherpa, then Recheck.</p>
      </>
    ) : (
      <Row label="Screen Recording" story="1,2"><span className="g-ok">{ic(Check, 12)}Allowed</span></Row>
    )}
    {variant === 'ax-off' ? (
      <>
        <Row label="Accessibility" help="Needed for Show line." story="5"><span className="g-warn"><Mark k="permission" />Not allowed</span><button className="p-act">Open System Settings</button><button className="p-act">Recheck</button></Row>
        <p className="g-tip" style={{ color: 'var(--you)' }} data-story="5">Privacy &amp; Security › Accessibility › turn on Sherpa, then Recheck.</p>
      </>
    ) : (
      <Row label="Accessibility" help="Needed for Show line." story="5"><span className="g-ok">{ic(Check, 12)}Allowed</span></Row>
    )}
    <Row label="Microphone" help="Needed for hold to talk." story="1,3"><span className="g-warn"><Mark k="permission" />Not allowed</span><button className="p-act">Open System Settings</button></Row>
    <Row label="Speech Recognition" help="Needed for on-device hold to talk." story="3"><span className="g-ok">{ic(Check, 12)}Allowed</span></Row>
    <Row label="Input Monitoring" help="Needed for global shortcuts." story="1"><span className="g-ok">{ic(Check, 12)}Allowed</span></Row>
  </Pane>
)
const General = () => (
  <Pane on="General">
    <Row label="Talk to Sherpa" help="Typing always works." story="3"><Seg items={['Voice + typing', 'Typing only']} on={0} /></Row>
    <Row label="Hold to talk" help="On-device. Stays on this Mac." story="3"><Kbd k={PTT} /></Row>
    <Row label="Shortcuts" help="Show line ⌘⌥L · Dismiss ⌘⌥. · Allow ⌘↵. Global; they do not take editor keys." story="5"><span className="g-mono">⌘⌥L</span></Row>
    <Row label="Always on top" story="2"><Toggle on /></Row>
    <Row label="Position" story="2"><span className="g-pos">{['Bottom right', 'Bottom left', 'Top right', 'Top left'].map((x, i) => <span key={x} data-on={i === 0 || undefined}>{x}</span>)}</span></Row>
    <Row label="Appearance" story="2"><Seg items={['Dark', 'Light', 'System']} on={2} /></Row>
    <Row label="Debug" story="2"><Toggle on={false} /></Row>
  </Pane>
)

const mk = (theme: 'dark' | 'light') => ({ theme, initial: S0, script: NOOP, play: 'once' as const, className: 'p3' })
export default function R3() {
  return (
    <div className="p3root">
      <section id="portrait" data-still="portrait"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait />}</Stage></section>
      <section id="portrait-expanded" data-still="portrait-expanded"><Stage {...mk('dark')} width={420} height={490}>{() => <Portrait mode="expanded" />}</Stage></section>
      <section id="portrait-light" data-still="portrait-light"><Stage {...mk('light')} width={420} height={430}>{() => <Portrait />}</Stage></section>
      <section id="portrait-edit" data-still="portrait-edit"><Stage {...mk('dark')} width={420} height={488}>{() => <Portrait mode="edit" />}</Stage></section>
      <section id="portrait-applied" data-still="portrait-applied"><Stage {...mk('dark')} width={420} height={460}>{() => <Portrait mode="applied" />}</Stage></section>
      <section id="portrait-listening" data-still="portrait-listening"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="listening" />}</Stage></section>
      <section id="portrait-show" data-still="portrait-show"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="show" />}</Stage></section>
      <section id="portrait-paused" data-still="portrait-paused"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="paused" />}</Stage></section>
      <section id="portrait-missing-key" data-still="portrait-missing-key"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="missing-key" />}</Stage></section>
      <section id="portrait-network" data-still="portrait-network"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="network" />}</Stage></section>
      <section id="portrait-capture" data-still="portrait-capture"><Stage {...mk('dark')} width={420} height={430}>{() => <Portrait mode="capture" />}</Stage></section>
      <section id="portrait-debug" data-still="portrait-debug"><Stage {...mk('dark')} width={420} height={560}>{() => <Portrait mode="debug" />}</Stage></section>
      <section id="portrait-os-hook" data-still="portrait-os-hook"><Stage {...mk('dark')} width={420} height={510}>{() => <Portrait mode="os-hook" />}</Stage></section>
      <section id="portrait-screen-recording" data-still="portrait-screen-recording"><Stage {...mk('dark')} width={420} height={530}>{() => <Portrait mode="screen-recording" />}</Stage></section>
      <section id="ring" data-still="ring"><Stage {...mk('dark')} width={900} height={376}>{() => <Ring />}</Stage></section>
      <section id="status" data-still="status"><Stage {...mk('dark')} width={520} height={380}>{() => <Status />}</Stage></section>
      <section id="settings" data-still="settings"><Stage {...mk('dark')} width={720} height={630}>{() => <Replies />}</Stage></section>
      <section id="settings-apps" data-still="settings-apps"><Stage {...mk('dark')} width={720} height={630}>{() => <AppsAccess />}</Stage></section>
      <section id="settings-access" data-still="settings-access"><Stage {...mk('dark')} width={720} height={630}>{() => <AppsAccess />}</Stage></section>
      <section id="settings-access-ax-off" data-still="settings-access-ax-off"><Stage {...mk('dark')} width={720} height={630}>{() => <AppsAccess variant="ax-off" />}</Stage></section>
      <section id="settings-access-mismatch" data-still="settings-access-mismatch"><Stage {...mk('dark')} width={720} height={630}>{() => <AppsAccess variant="mismatch" />}</Stage></section>
      <section id="settings-input" data-still="settings-input"><Stage {...mk('dark')} width={720} height={630}>{() => <General />}</Stage></section>
      <section id="settings-window" data-still="settings-window"><Stage {...mk('dark')} width={720} height={630}>{() => <General />}</Stage></section>
    </div>
  )
}
