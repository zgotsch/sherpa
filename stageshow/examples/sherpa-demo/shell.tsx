import type { ReactNode } from 'react'
import { Bar, Collapse, States, Text, Window } from '../../kit'
import {
  MODE_HINT_REFERENCE,
  MODE_HINT_TEACHING,
  MODE_REFERENCE,
  MODE_TEACHING,
} from './copy'
import './sherpa.css'

export type StatusTone =
  | 'watching'
  | 'thinking'
  | 'paused'
  | 'needs'
  | 'idle'

export type Mode = 'teaching' | 'reference'

export type HistoryEntry = {
  context: string
  text: string
  attention?: boolean
}

type ShellProps = {
  status: StatusTone
  paused?: boolean
  mode?: Mode
  pressed?: 'ask' | 'pause' | 'voice' | 'send' | 'mode' | null
  askOpen?: boolean
  askDraft?: string
  yourPlace?: string
  historyEntries?: HistoryEntry[]
  historyIdle?: ReactNode
  historyBody?: ReactNode
  permissionActions?: boolean
}

export function SherpaShell({
  status,
  paused = false,
  mode = 'teaching',
  pressed = null,
  askOpen = false,
  askDraft = '',
  yourPlace = '',
  historyEntries = [],
  historyIdle,
  historyBody,
  permissionActions = false,
}: ShellProps) {
  return (
    <Window title="Sherpa" className="sh-win" lights="color">
      <div className="sh-body">
        <div className="sh-intro">
          <Text className="sh-title">Sherpa</Text>
          <Text className="sh-sub">
            {mode === 'teaching' ? MODE_HINT_TEACHING : MODE_HINT_REFERENCE}
          </Text>
        </div>

        <div className="sh-status" data-phase={status}>
          <States
            className="sh-status-states"
            value={status}
            align="center"
            states={{
              watching: (
                <span className="sh-status-label" data-tone="watching">
                  Watching Zed Preview
                </span>
              ),
              thinking: (
                <span className="sh-status-label" data-tone="thinking">
                  Thinking · Zed Preview
                </span>
              ),
              paused: (
                <span className="sh-status-label" data-tone="paused">
                  Paused
                </span>
              ),
              needs: (
                <span className="sh-status-label" data-tone="needs">
                  Needs Screen Recording
                </span>
              ),
              idle: (
                <span className="sh-status-label" data-tone="idle">
                  Idle
                </span>
              ),
            }}
          />
        </div>

        <div className="sh-place" data-target="your-place">
          <Text className="sh-place-text">
            {yourPlace || 'Your place'}
          </Text>
        </div>

        <div className="sh-modes" data-mode={mode}>
          <span
            className="sh-mode"
            data-on={mode === 'teaching' || undefined}
            data-target="mode-teaching"
            data-cursor="pointer"
          >
            {MODE_TEACHING}
          </span>
          <span
            className="sh-mode"
            data-on={mode === 'reference' || undefined}
            data-target="mode-reference"
            data-cursor="pointer"
            data-pressed={pressed === 'mode' || undefined}
          >
            {MODE_REFERENCE}
          </span>
        </div>

        <div className="sh-actions">
          <span
            className="sh-chip"
            data-target="pause"
            data-cursor="pointer"
            data-on={paused || undefined}
            data-pressed={pressed === 'pause' || undefined}
          >
            Pause
          </span>
          <span
            className="sh-chip sh-chip--accent"
            data-target="ask-sherpa"
            data-cursor="pointer"
            data-pressed={pressed === 'ask' || undefined}
          >
            Ask Sherpa
          </span>
          <Bar w={72} h={28} r={8} tone={1} />
        </div>

        {permissionActions ? (
          <div className="sh-actions sh-actions--perm">
            <span className="sh-chip sh-chip--accent">Screen Recording…</span>
            <span className="sh-chip">Recheck</span>
          </div>
        ) : null}

        <Collapse open={askOpen} solid>
          <div className="sh-ask" data-target="ask-panel">
            <div className="sh-ask-row">
              <div className="sh-ask-field" data-target="ask-field">
                <Text className="sh-ask-draft">
                  {askDraft || 'What am I missing?'}
                </Text>
              </div>
              <span
                className="sh-chip sh-chip--mic"
                data-target="ask-voice"
                data-cursor="pointer"
                data-pressed={pressed === 'voice' || undefined}
              >
                Mic
              </span>
              <span
                className="sh-chip sh-chip--accent"
                data-target="ask-send"
                data-cursor="pointer"
                data-pressed={pressed === 'send' || undefined}
              >
                Send
              </span>
            </div>
          </div>
        </Collapse>

        <div className="sh-history">
          <Text className="sh-history-kicker">Sherpa</Text>
          {historyBody}
          {historyIdle}
          {historyEntries.map((entry, i) => (
            <div
              key={`${entry.context}-${i}`}
              className="sh-history-entry"
              data-attention={entry.attention || undefined}
            >
              <div className="sh-history-place">
                <span className="sh-attn-slot">
                  {entry.attention ? <span className="sh-attn" /> : null}
                </span>
                <Text className="sh-history-place-text">{entry.context}</Text>
              </div>
              <Text className="sh-history-text">{entry.text}</Text>
            </div>
          ))}
        </div>
      </div>
    </Window>
  )
}
