import { Stage, Text } from '../../kit'
import { ASK_QUEUED, PRIOR_NOTE, PRIOR_PLACE } from '../sherpa-demo/copy'
import { SherpaShell } from '../sherpa-demo/shell'

// Additive still: Thinking after Ask Sherpa — history keeps prior place.

const state = { phase: 'thinking' as const }

export default function SherpaThinking() {
  return (
    <Stage
      width={640}
      height={360}
      compact={{ below: 600, width: 358, height: 320 }}
      theme="dark"
      fidelity="standard"
      initial={state}
      poster={state}
      className="look-sherpa sh"
    >
      {() => (
        <SherpaShell
          yourPlace='auth.rs'
          status="thinking"
          askOpen
          askDraft="What am I missing?"
          historyEntries={[{ context: PRIOR_PLACE, text: PRIOR_NOTE }]}
          historyIdle={<Text className="sh-sending">{ASK_QUEUED}</Text>}
        />
      )}
    </Stage>
  )
}
