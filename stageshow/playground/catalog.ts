// Sherpa ships one product demo. Extra example folders under examples/ still
// appear via the glob below if added later.
const curated = [
  {
    id: 'sherpa-demo',
    name: 'Sherpa portrait',
    kind: 'Scene',
    note: 'Ask Sherpa → Thinking → conversation history; quiet your-place line; Pause. Explain-as-we-go reply style (Settings → Replies).',
  },
  {
    id: 'sherpa-first-run',
    name: 'First run',
    kind: 'Scene',
    note: 'First-run Sherpa copy: peer tone, Ask Sherpa, no Decisions jargon.',
  },
  {
    id: 'sherpa-paused',
    name: 'Paused',
    kind: 'Scene',
    note: 'Paused status — no capture or asks.',
  },
  {
    id: 'sherpa-thinking',
    name: 'Thinking',
    kind: 'Scene',
    note: 'Ask queued / Thinking with conversation history + your-place line.',
  },
  {
    id: 'sherpa-needs-permission',
    name: 'Needs permission',
    kind: 'Scene',
    note: 'Screen Recording steps as plain numbered copy.',
  },
  {
    id: 'sherpa-settings',
    name: 'Settings',
    kind: 'Scene',
    note: 'Five Settings sections from #7 — Access / Input follow-up is separate.',
  },
  {
    id: 'sherpa-reference',
    name: 'Just the answer',
    kind: 'Scene',
    note: 'Just-the-answer conversation history; attention mark on the latest note.',
  },
] as const

const listed = new Set<string>(curated.map((example) => example.id))
const extra = Object.keys(import.meta.glob('../examples/*/index.tsx'))
  .map((path) => path.split('/').at(-2)!)
  .filter((id) => !listed.has(id))
  .sort()
  .map((id) => ({
    id,
    name: id
      .split('-')
      .map((word) => word[0].toUpperCase() + word.slice(1))
      .join(' '),
    kind: 'Example',
    group: 'Kit',
    note: 'A new example, not yet listed in the catalog.',
  }))

export const examples = [
  ...curated.map((example) => ({ ...example, group: 'Scenes' })),
  ...extra,
]
export const groups = ['Scenes', 'Kit']
