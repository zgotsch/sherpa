// Living product mock is design/scene (sherpa-design-r3). Stale sherpa-* scenes were removed.
const curated = [
  {
    id: 'sherpa-design-r3',
    name: 'Sherpa design r3',
    kind: 'Scene',
    note: 'Portrait, listening, paused, errors, and Settings → Replies / Apps & Access / General.',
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
