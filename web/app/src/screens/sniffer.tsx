import { useEffect, useMemo, useRef, useState } from 'preact/hooks'

import { connection, type WsEvent } from '../api/ws'
import { Card } from '../components/ui'
import { deviceClock, UNANCHORED_CLOCK_HINT } from '../format'
import { type Added, lossOf, RING_CAPACITY, type Stream, type StreamRow, withAdded } from './stream-rows'
import { type Heard, useStream } from './use-stream'

const RATE_WINDOW_MS = 1000

const RATE_TICK_MS = 500

interface SnifferFrame {
  ts_ms: number
  dir: 'tx' | 'rx' | 'reply'
  width: string
  adapter_id: number
  attempt: number
  hex: string
  target: { kind: string; id?: number } | null
  name: string
  detail: string | null
  is_query: boolean
}

interface SnifferBatch {
  dropped_since: number
  frames: SnifferFrame[]
}

interface ShownFrame {
  frame: SnifferFrame
  time: string
  anchored: boolean
  target: string
  hay: string
}

type Row = StreamRow<ShownFrame>
type FrameStream = Stream<ShownFrame>

const NO_FRAMES: FrameStream = { rows: [], lastId: 0 }

interface RenderedRow {
  row: Row
  delta: number | null
}

type DirFilter = 'all' | 'tx' | 'rx' | 'reply'

const DIR_GLYPH: Record<string, string> = { tx: '→', rx: '↔', reply: '←' }

function targetLabel(target: SnifferFrame['target']): string {
  if (!target) return '—'
  switch (target.kind) {
    case 'short':
      return `short ${target.id}`
    case 'group':
      return `group ${target.id}`
    case 'broadcast':
      return 'broadcast'
    case 'broadcast_unaddressed':
      return 'broadcast (unaddressed)'
    default:
      return target.id === undefined ? target.kind : `${target.kind} ${target.id}`
  }
}

function rowText(row: Row): string {
  if (row.kind === 'mark') return `--- ${row.text} ---`
  const { frame, time, target } = row.item
  return [time, DIR_GLYPH[frame.dir] ?? '?', frame.hex.padEnd(8), frame.name, frame.detail ?? '', target].join('  ')
}

const asText = (rows: readonly Row[]) => rows.map(rowText).join('\n')

const frameOf = (row: Row | undefined) => (row?.kind === 'item' ? row.item.frame : null)

function withDeltas(shown: readonly Row[], rendered: readonly Row[], hidden: number): RenderedRow[] {
  let previous = frameOf(shown.slice(0, hidden).findLast((row) => row.kind === 'item'))
  return rendered.map((row) => {
    const frame = frameOf(row)
    const delta = frame && previous ? frame.ts_ms - previous.ts_ms : null
    previous = frame ?? previous
    return { row, delta }
  })
}

function useRate() {
  const [rate, setRate] = useState(0)
  const recent = useRef<number[]>([])
  const count = (frames: number) => {
    const now = Date.now()
    const kept = recent.current.filter((at) => now - at < RATE_WINDOW_MS)
    recent.current = [...kept, ...Array.from({ length: frames }, () => now)]
    setRate(recent.current.length)
  }
  useEffect(() => {
    const id = setInterval(() => count(0), RATE_TICK_MS)
    return () => clearInterval(id)
  }, [])
  const resetRate = () => {
    recent.current = []
    setRate(0)
  }
  return { rate, count, resetRate }
}

export function Sniffer() {
  const [paused, setPaused] = useState(false)
  const [dir, setDir] = useState<DirFilter>('all')
  const [hideQueries, setHideQueries] = useState(false)
  const [needle, setNeedle] = useState('')
  const { rate, count, resetRate } = useRate()
  const read = (event: WsEvent): Heard<FrameStream> | null => {
    if (event.type === 'DropNotice') return { lost: (event as unknown as { dropped_count?: number }).dropped_count ?? 0 }
    if (event.type !== 'SnifferBatch') return null
    const batch = event.payload as SnifferBatch
    count(batch.frames.length)
    return { lost: batch.dropped_since, next: paused ? undefined : (stream) => withAdded(stream, addedFrames(batch)) }
  }
  const { running, setRunning, stream, dropped, view, follow, setFollowing, listRef, onScroll, clear } = useStream<ShownFrame, FrameStream>({
    channel: 'sniffer',
    empty: NO_FRAMES,
    read,
    isShown: (shown) => matches(shown, dir, hideQueries, needle.trim().toLowerCase()),
    filter: [dir, hideQueries, needle],
  })
  const rendered = useMemo(() => withDeltas(view.shown, view.rendered, view.hidden), [view])

  return (
    <>
      <div class="crumbs">
        <a href="#/">Adapter 0</a> / DALI sniffer
      </div>
      <div class="head">
        <h1>DALI sniffer</h1>
        <span class="spacer" />
        <span class="sub">{running ? 'capturing' : 'stopped'}</span>
      </div>
      <p class="hint">
        Every frame on the wire — ours, the other master's, and the answers — decoded as it
        happens. Capturing costs the controller nothing while this is stopped.
      </p>
      <Card title="Bus traffic">
        <div class="snf-bar">
          <button
            class={running ? 'btn stop' : 'btn primary'}
            onClick={() => {
              if (running) resetRate()
              setRunning(!running)
            }}
          >
            {running ? 'Stop' : 'Start'}
          </button>
          <button class="btn ghost" disabled={!running} onClick={() => setPaused((p) => !p)}>
            {paused ? 'Resume' : 'Pause'}
          </button>
          <button
            class="btn ghost"
            onClick={() => {
              clear()
              resetRate()
            }}
          >
            Clear
          </button>
          <div class="snf-sep" />
          <div class="snf-filter">
            {(['all', 'tx', 'rx', 'reply'] as DirFilter[]).map((d) => (
              <button class={dir === d ? 'on' : undefined} onClick={() => setDir(d)}>
                {d === 'all' ? 'All' : d.toUpperCase()}
              </button>
            ))}
          </div>
          <div class="snf-filter">
            <button class={hideQueries ? undefined : 'on'} onClick={() => setHideQueries(false)}>
              All frames
            </button>
            <button class={hideQueries ? 'on' : undefined} onClick={() => setHideQueries(true)}>
              Hide queries
            </button>
          </div>
          <div class="snf-filter">
            <button class={follow ? 'on' : undefined} onClick={() => setFollowing(true)}>
              Follow
            </button>
            <button class={follow ? undefined : 'on'} onClick={() => setFollowing(false)}>
              Manual
            </button>
          </div>
          <input
            class="snf-search"
            placeholder="addr / hex"
            value={needle}
            onInput={(e) => setNeedle((e.target as HTMLInputElement).value)}
          />
          <div class="snf-sep" />
          <button
            class="btn ghost"
            disabled={!view.shown.length}
            onClick={() => void navigator.clipboard?.writeText(asText(view.shown))}
          >
            Copy
          </button>
        </div>
        {running ? (
          <FrameLog rendered={rendered} hidden={view.hidden} logRef={listRef} onScroll={onScroll} />
        ) : (
          <IdleNote />
        )}
        <div class="snf-foot">
          <span>
            <b>{rate}</b> frames/s
          </span>
          <span>
            <b>{stream.rows.length}</b> buffered / {RING_CAPACITY}
          </span>
          {view.hidden > 0 && (
            <span>
              showing newest <b>{view.rendered.length}</b> of {view.shown.length}
            </span>
          )}
          {view.newer > 0 && (
            <span>
              <b>{view.newer}</b> newer
            </span>
          )}
          <span class={dropped ? 'bad' : undefined}>
            <b>{dropped}</b> dropped
          </span>
          <span>
            tap <b>{running ? 'on' : 'off'}</b>
          </span>
          <span>{follow ? 'following' : 'held'}</span>
          {connection.value !== 'live' && <span class="bad">socket {connection.value}</span>}
        </div>
      </Card>
    </>
  )
}

function IdleNote() {
  return (
    <div class="snf-idle">
      The sniffer is off. Nothing is captured and nothing is sent until you start it.
    </div>
  )
}

function FrameLog({
  rendered,
  hidden,
  logRef,
  onScroll,
}: {
  rendered: RenderedRow[]
  hidden: number
  logRef: { current: HTMLDivElement | null }
  onScroll: (event: Event) => void
}) {
  if (!rendered.length) {
    return <div class="snf-idle">Listening — no frames yet.</div>
  }
  return (
    <div class="snf-log" ref={logRef} onScroll={onScroll}>
      <div class="snf-row snf-head">
        <span>Time</span>
        <span>+ms</span>
        <span />
        <span>Hex</span>
        <span>Command</span>
        <span>Target</span>
      </div>
      {hidden > 0 && (
        <div class="snf-trunc">
          {hidden.toLocaleString()} older matching frame(s) held back from the view — still
          buffered, and Copy takes all of them
        </div>
      )}
      {rendered.map(({ row, delta }) =>
        row.kind === 'mark' ? (
          <div class="snf-gap" key={row.id}>
            {row.text}
          </div>
        ) : (
          <FrameRow shown={row.item} delta={delta} key={row.id} />
        ),
      )}
    </div>
  )
}

function FrameRow({ shown, delta }: { shown: ShownFrame; delta: number | null }) {
  const { frame: f, time, anchored, target } = shown
  return (
    <div class={`snf-row${f.attempt > 0 ? ' retry' : ''}`}>
      <span class="snf-t" title={anchored ? undefined : UNANCHORED_CLOCK_HINT}>
        {time}
      </span>
      <span class="snf-d">{delta === null ? '—' : delta}</span>
      <span class={`snf-dir ${f.dir}`}>{DIR_GLYPH[f.dir] ?? '?'}</span>
      <span class="snf-hex">{f.hex}</span>
      <span class={`snf-name${f.name.startsWith('COMMAND 0x') || f.name.startsWith('EXTENDED 0x') ? ' unknown' : ''}`}>
        {f.name}
        {f.is_query && <span class="snf-q"> ?</span>}
        {f.detail && <span class="snf-detail"> {f.detail}</span>}
        {f.attempt > 0 && <span class="snf-retry"> retry {f.attempt}</span>}
      </span>
      <span class="snf-tgt">{target}</span>
    </div>
  )
}

function shownFrame(frame: SnifferFrame): ShownFrame {
  const target = targetLabel(frame.target)
  const { text, anchored } = deviceClock(frame.ts_ms)
  const hay = `${frame.hex} ${frame.name} ${frame.detail ?? ''} ${target}`.toLowerCase()
  return { frame, time: text, anchored, target, hay }
}

function addedFrames({ dropped_since, frames }: SnifferBatch): Added<ShownFrame>[] {
  const lost = lossOf(dropped_since, `${dropped_since} frame(s) dropped — the tap could not keep up`)
  return [...lost, ...frames.map((frame): Added<ShownFrame> => ({ kind: 'item', item: shownFrame(frame) }))]
}

function matches({ frame, hay }: ShownFrame, dir: DirFilter, hideQueries: boolean, needle: string): boolean {
  if (dir !== 'all' && frame.dir !== dir) return false
  if (hideQueries && frame.is_query) return false
  return hay.includes(needle)
}
