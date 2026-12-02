import { Stage, Text } from '../../kit'
import { PERMISSION_MISSING } from '../sherpa-demo/copy'
import { SherpaShell } from '../sherpa-demo/shell'

// Additive still: Needs Screen Recording — plain numbered steps, no mise/dev copy.

const state = { phase: 'needs' as const }

export default function SherpaNeedsPermission() {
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
          status="needs"
          permissionActions
          historyIdle={
            <Text className="sh-idle-copy">
              {PERMISSION_MISSING.split('\n').map((line) => (
                <span key={line} style={{ display: 'block' }}>
                  {line}
                </span>
              ))}
            </Text>
          }
        />
      )}
    </Stage>
  )
}
