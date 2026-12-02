import { Stage } from '../../kit'
import { PRIOR_PLACE, SHERPA_PLACE } from '../sherpa-demo/copy'
import { SherpaShell } from '../sherpa-demo/shell'

// Additive still: Just the answer — terse Sherpa history, attention on latest note.

const state = { phase: 'reference' as const }

export default function SherpaReference() {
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
          status="watching"
          mode="reference"
          historyEntries={[
            { context: PRIOR_PLACE, text: 'Middleware — tokens before the handler.' },
            {
              context: SHERPA_PLACE,
              text: 'Surface the Result at the call site.',
              attention: true,
            },
          ]}
        />
      )}
    </Stage>
  )
}
