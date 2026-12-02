import { Stage, Text } from '../../kit'
import { FIRST_RUN_COPY } from '../sherpa-demo/copy'
import { SherpaShell } from '../sherpa-demo/shell'

// Additive still: first-run Sherpa card — peer tone, Ask Sherpa, no Decisions jargon.

const state = { phase: 'first' as const }

export default function SherpaFirstRun() {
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
          yourPlace=''
          status="idle"
          historyIdle={<Text className="sh-idle-copy">{FIRST_RUN_COPY}</Text>}
        />
      )}
    </Stage>
  )
}
