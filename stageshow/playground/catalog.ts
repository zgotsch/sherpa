// Sherpa ships one product demo. Extra example folders under examples/ still
// appear via the glob below if added later.
const curated = [
  {
    id: 'sherpa-demo',
    name: 'Sherpa portrait',
    kind: 'Scene',
    note: 'Companion portrait with fixed 38px titlebar; Comment now streams a Sherpa note, then Pause hard-stops.',
  },
  {
    id: 'sherpa-settings',
    name: 'Sherpa settings',
    kind: 'Scene',
    note: 'Five-section Settings: Coach dial + interrupt, Apps allowlist, Access, Input stub, Window always-on-top.',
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
    kind: 'Reference',
    group: 'Kit',
    note: 'A new example, not yet listed in the catalog.',
  }))

export const examples = [
  ...curated.map((example) => ({ ...example, group: 'Scenes' })),
  ...extra,
]
export const groups = ['Scenes', 'Kit']
