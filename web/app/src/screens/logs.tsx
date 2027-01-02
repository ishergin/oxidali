import { useEffect, useState } from 'preact/hooks'

import type { LogLevel } from '../api/types'
import { connection, setLogLevel, type WsEvent } from '../api/ws'
import { Card } from '../components/ui'
import { deviceClock, UNANCHORED_CLOCK_HINT } from '../format'
import { type LogBatch, type LogLine, type LogStream, NO_LOG, withLogBatch } from './log-lines'
import { RING_CAPACITY, type StreamRow } from './stream-rows'
import { type Heard, useStream } from './use-stream'

const LEVELS: LogLevel[] = ['error', 'warn', 'info', 'debug']

interface ShownLine {
  line: LogLine
  time: string
  anchored: boolean
  hay: string
}

function shownLine(line: LogLine): ShownLine {
  const { text, anchored } = deviceClock(line.ts_ms)
  return { line, time: text, anchored, hay: `${line.target} ${line.text}`.toLowerCase() }
}

function readLines(event: WsEvent): Heard<LogStream<ShownLine>> | null {
  if (event.type !== 'LogBatch') return null
  const batch = event.payload as LogBatch
  return { lost: batch.dropped_since, next: (stream) => withLogBatch(stream, batch, shownLine) }
}

function matches({ line, hay }: ShownLine, level: LogLevel, needle: string): boolean {
  return LEVELS.indexOf(line.level) <= LEVELS.indexOf(level) && hay.includes(needle)
}

export function Logs() {
  const [level, setLevel] = useState<LogLevel>('warn')
  const [needle, setNeedle] = useState('')
  useEffect(() => setLogLevel(level), [level])
  const { running, setRunning, stream, dropped, view, follow, setFollowing, listRef, onScroll, clear } = useStream<ShownLine, LogStream<ShownLine>>({
    channel: 'logs',
    empty: NO_LOG,
    read: readLines,
    isShown: (line) => matches(line, level, needle.trim().toLowerCase()),
    filter: [level, needle],
  })

  return (
    <>
      <div class="crumbs">
        <a href="#/">System</a> / Log
      </div>
      <div class="head">
        <h1>Firmware log</h1>
        <span class="spacer" />
        <span class="sub">{running ? 'streaming' : 'stopped'}</span>
      </div>
      <p class="hint">
        What the controller is saying, live — including the ESP-IDF components that never reach a
        Rust log macro. The controller keeps a small warn-level ring even with this screen closed,
        so subscribing shows you what happened just before you looked.
      </p>
      <Card title="Log stream">
        <div class="log-bar">
          <button
            class={running ? 'btn stop' : 'btn primary'}
            onClick={() => setRunning(!running)}
          >
            {running ? 'Stop' : 'Start'}
          </button>
          <button class="btn ghost" onClick={clear}>
            Clear
          </button>
          <div class="log-sep" />
          <div class="log-levels">
            {LEVELS.map((option) => (
              <button class={level === option ? 'on' : undefined} onClick={() => setLevel(option)}>
                {option[0].toUpperCase() + option.slice(1)}
              </button>
            ))}
          </div>
          <div class="log-levels">
            <button class={follow ? 'on' : undefined} onClick={() => setFollowing(true)}>
              Follow
            </button>
            <button class={follow ? undefined : 'on'} onClick={() => setFollowing(false)}>
              Manual
            </button>
          </div>
          <input
            class="log-search"
            placeholder="module / text"
            value={needle}
            onInput={(e) => setNeedle((e.target as HTMLInputElement).value)}
          />
        </div>
        {running ? (
          <LogList rendered={view.rendered} hidden={view.hidden} listRef={listRef} onScroll={onScroll} />
        ) : (
          <div class="log-idle">
            The log is off. The controller keeps a small warn-level ring; nothing is sent until you
            start.
          </div>
        )}
        <div class="log-foot">
          <span>
            level <b>{level}</b>
          </span>
          <span>
            <b>{stream.rows.length}</b> buffered / {RING_CAPACITY}
          </span>
          <span class={dropped ? 'bad' : undefined}>
            <b>{dropped}</b> dropped
          </span>
          {view.newer > 0 && (
            <span>
              <b>{view.newer}</b> newer
            </span>
          )}
          <span>{follow ? 'following' : 'held'}</span>
          {connection.value !== 'live' && <span class="bad">socket {connection.value}</span>}
        </div>
      </Card>
    </>
  )
}

function LogList({
  rendered,
  hidden,
  listRef,
  onScroll,
}: {
  rendered: readonly StreamRow<ShownLine>[]
  hidden: number
  listRef: { current: HTMLDivElement | null }
  onScroll: (event: Event) => void
}) {
  if (!rendered.length) {
    return <div class="log-idle">Listening — nothing at this level yet.</div>
  }
  return (
    <div class="log-list" ref={listRef} onScroll={onScroll}>
      {hidden > 0 && (
        <div class="log-replay">
          {hidden.toLocaleString()} older line(s) held back from the view — still buffered
        </div>
      )}
      {rendered.map((row) => (
        <LogRow row={row} key={row.id} />
      ))}
    </div>
  )
}

function LogRow({ row }: { row: StreamRow<ShownLine> }) {
  if (row.kind === 'mark') return <div class={row.isLoss ? 'log-gap' : 'log-restart'}>{row.text}</div>
  const { line, time, anchored } = row.item
  return (
    <div class={`log-row${line.level === 'error' ? ' error' : ''}`}>
      <span class="log-t" title={anchored ? undefined : UNANCHORED_CLOCK_HINT}>
        {time}
      </span>
      <span class={`log-lvl ${line.level}`}>{line.level}</span>
      <span class="log-tag">{line.target}</span>
      <span class="log-msg">{line.text}</span>
    </div>
  )
}
