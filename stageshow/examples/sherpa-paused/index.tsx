import { Stage, Text } from '../../kit'
import { SherpaShell } from '../sherpa-demo/shell'

// Additive still: Paused hard-stop — no Ask, no capture. Shares sherpa-demo shell.

const state = {
  phase: 'paused' as const,
}

export default function SherpaPaused() {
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
          status="paused"
          paused
          historyIdle={<Text className="sh-sending">Paused — no capture or asks.</Text>}
        />
      )}
    </Stage>
  )
}
