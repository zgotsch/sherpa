// Shared brief content for every design version, so the passes are comparable.
// Strings kept from the app where they still apply: "Idle", "Watching <app>",
// "Paused", "Needs Screen Recording" (src/ui.rs), "OpenAI API key",
// "Saved to Keychain", "Never logged." (src/settings.rs), the six allowlist
// entries (src/capture/allowlist.rs). "Thinking" and everything about modes,
// voice and place memory are new per the approved P0s.

export const EDITOR = 'Zed'
export const FILE = 'day07.ml'

export const STATUS = [
  { key: 'idle', label: 'Idle', hint: 'No editor in front' },
  { key: 'watching', label: `Watching ${EDITOR}`, hint: 'Looking at day07.ml' },
  { key: 'thinking', label: 'Thinking', hint: 'Reading your last change' },
  { key: 'paused', label: 'Paused', hint: 'Not looking, not listening' },
  { key: 'permission', label: 'Needs Screen Recording', hint: 'Turn it on to continue' },
] as const
export type StatusKey = (typeof STATUS)[number]['key']

export const PLACE = {
  title: 'Day 7, part 2',
  goal: 'Re-rank hands with J as a joker',
  done: 'Part 1 accepted',
}

export type Entry = { id: string; who: 'you' | 'sherpa'; via?: 'voice' | 'typed'; time: string; text: string; ref?: string; kind?: 'answer' | 'mistake' | 'nudge' }

export const HISTORY: Entry[] = [
  { id: 'q1', who: 'you', via: 'voice', time: '9:41', text: 'How do I split a line on spaces in OCaml?' },
  { id: 'a1', who: 'sherpa', time: '9:41', kind: 'answer', text: 'String.split_on_char gives you a list. Match it straight into [hand; bid].' },
  { id: 'n1', who: 'sherpa', time: '9:52', kind: 'nudge', text: 'Part 1 passed. Part 2 changes one rule: J is now wild. Start with strength.' },
  { id: 'm1', who: 'sherpa', time: '9:58', kind: 'mistake', ref: 'day07.ml:8', text: 'That branch returns b1, the bid. What does List.sort expect compare_hands to give back?' },
]
export const LATEST = HISTORY[HISTORY.length - 1]

export const CODE = [
  'let compare_hands (h1, b1) (h2, b2) =',
  '  let s1 = strength h1 and s2 = strength h2 in',
  '  if s1 <> s2 then b1',
  '  else compare (cards h1) (cards h2)',
  '',
  'let () =',
  '  let hands = In_channel.input_lines stdin |> List.map parse in',
  '  hands |> List.sort compare_hands |> score |> print_int',
]
export const CODE_START = 6
export const RING_LINE = 3 // index (1-based) into CODE: "if s1 <> s2 then b1" = line 8

export const SETTINGS = {
  privacy: 'Sherpa only looks at the apps below, only while one is in front, and never while paused.',
  replies: {
    modes: ['Explain as we go', 'Just the answer'],
    modeHelp: {
      'Explain as we go': "Explain as we go adds context when you're in unfamiliar code.",
      'Just the answer': 'Just the answer stays brief.',
    },
    speak: ['When I ask', 'When I seem stuck', 'When I make a mistake'],
  },
  apps: ['Zed', 'Zed Preview', 'Visual Studio Code', 'VS Code Insiders', 'Cursor'],
  access: {
    key: { label: 'OpenAI API key', value: 'sk-…3f9a', status: 'Saved to Keychain', note: 'Never logged.' },
    screen: { label: 'Screen Recording', ok: true, status: 'Allowed' },
    mic: { label: 'Microphone', ok: false, status: 'Not allowed', fix: 'Open Privacy & Security, choose Microphone, and turn on Sherpa.' },
  },
  input: { modes: ['Voice', 'Typing'], ptt: ['⌥', 'Space'] },
  window: { onTop: true, positions: ['Right of editor', 'Left of editor', 'Floating'] },
}

// ---- Round 2 (Linear revision): peer copy for a Principal Engineer,
// no task-manager concept. Round-1 exports above are left untouched for the old scenes.
export const R2_PLACE = { text: 'Day 7 · part 2, J as joker', inferred: true }
export const R2_HISTORY: Entry[] = [
  { id: 'r0', who: 'you', via: 'typed', time: '9:05', text: 'Read stdin lines in OCaml' },
  { id: 'r1', who: 'sherpa', time: '9:06', kind: 'answer', text: 'In_channel.input_lines stdin (OCaml 5.1+) returns a string list.' },
  { id: 'r2', who: 'you', via: 'voice', time: '9:41', text: 'Split a line on spaces' },
  { id: 'r3', who: 'sherpa', time: '9:41', kind: 'answer', text: "String.split_on_char ' ' gives a list; match it as …" },
  { id: 'r4', who: 'sherpa', time: '9:52', kind: 'nudge', text: 'Part 1 passes. Part 2: J is wild, only strength changes.' },
  { id: 'r5', who: 'sherpa', time: '9:58', kind: 'mistake', ref: 'day07.ml:8', text: 'Line 8 returns b1, the bid. List.sort needs a negative, zero or positive int from compare_hands.' },
]
export const R2_LATEST = R2_HISTORY[R2_HISTORY.length - 1]
export const R2_LADDER = ['Only when I ask', 'Also when I seem stuck', 'Also when I make a mistake']
export const R2_MODE_HELP = {
  'Explain as we go': "Explain as we go adds context when you're in unfamiliar code.",
  'Just the answer': 'Just the answer stays brief.',
}
export const R2_STATUS = [
  { key: 'idle', label: 'Idle', hint: 'No editor in front' },
  { key: 'watching', label: `Watching ${EDITOR}`, hint: 'day07.ml' },
  { key: 'thinking', label: 'Thinking', hint: 'Reading your last change' },
  { key: 'paused', label: 'Paused', hint: 'Not looking or listening' },
  { key: 'permission', label: 'Needs Screen Recording', hint: 'Turn it on to continue' },
] as const
