// Portrait / tray strings mirrored from src/ui.rs + permission hints.
// Keep in sync when Rune copy changes. Agent name is only ever "Sherpa".
// Peer tone: principal engineer companion.

export const IDLE_COPY = 'Watching the editor. Ask Sherpa if you want a take.'

export const ASK_QUEUED = 'Looking at the editor…'

export const ASK_PAUSED = 'Unpause to Ask Sherpa.'

export const ASK_MISSING_KEY = 'Add an API key in Settings, then Ask Sherpa.'

export const ASK_PLACEHOLDER = 'What am I missing?'

export const SHERPA_NOTE =
  'That error path swallows the Result — surface it at the call site before the next retry.'

export const SHERPA_PLACE = 'Zed · auth.rs'

export const PRIOR_NOTE =
  "You're in the middleware layer — tokens get checked before the handler runs."

export const PRIOR_PLACE = 'Zed · middleware.ts'

export const PERMISSION_MISSING =
  'Turn on Screen Recording for Sherpa in System Settings → Privacy & Security, then tap Recheck.'

export const PERMISSION_MISMATCH =
  "Screen Recording is on in Settings but Sherpa still can't see the editor. Toggle Sherpa off, then on, quit and reopen Sherpa, then tap Recheck."

export const FIRST_RUN_COPY =
  "Sherpa. Principal-engineer peer on allowlisted editors. Ask Sherpa — or ask what you're missing."

export const MODE_EXPLAIN = 'Explain as we go'
export const MODE_ANSWER = 'Just the answer'

export const MODE_HINT_EXPLAIN = 'Explain as we go — on unfamiliar ground, explain context as you go.'
export const MODE_HINT_ANSWER = 'Just the answer — terse.'

export const PLACE_ASK = 'What are you working on?'
export const PLACE_PLACEHOLDER = 'Your place'
export const PLACE_EXAMPLE = 'auth middleware'
