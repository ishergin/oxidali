import type { ComponentChildren } from 'preact'

import { connection } from '../api/ws'
import { RING_CAPACITY } from './stream-rows'

export function StreamSwitch({ running, turn }: { running: boolean; turn: () => void }) {
  return (
    <button class={running ? 'btn' : 'btn primary'} onClick={turn}>
      {running ? 'Stop' : 'Start'}
    </button>
  )
}

interface StreamFootProps {
  buffered: number
  dropped: number
  newer: number
  follow: boolean
  children: ComponentChildren
}

export function StreamFoot({ buffered, dropped, newer, follow, children }: StreamFootProps) {
  return (
    <div class="stream-foot">
      {children}
      <span>
        <b>{buffered}</b> buffered / {RING_CAPACITY}
      </span>
      {newer > 0 && (
        <span>
          <b>{newer}</b> newer
        </span>
      )}
      <span class={dropped ? 'bad' : undefined}>
        <b>{dropped}</b> dropped
      </span>
      <span>{follow ? 'following' : 'held'}</span>
      {connection.value !== 'live' && <span class="bad">socket {connection.value}</span>}
    </div>
  )
}
