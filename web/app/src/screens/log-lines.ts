import type { LogLevel } from '../api/types.js'
import { type Added, lossOf, type Stream, withAdded } from './stream-rows.js'

export interface LogLine {
  ts_ms: number
  seq: number
  level: LogLevel
  target: string
  text: string
}

export interface LogBatch {
  dropped_since: number
  lines: LogLine[]
}

export interface LogStream<T> extends Stream<T> {
  seen: ReadonlySet<number>
}

export const NO_LOG: LogStream<never> = { rows: [], lastId: 0, seen: new Set() }

const lossText = (lost: number) => `${lost} line(s) dropped — the ring filled faster than the socket drained it`

export function withLogBatch<T>(stream: LogStream<T>, { dropped_since, lines }: LogBatch, itemOf: (line: LogLine) => T): LogStream<T> {
  const fresh = lines.filter(({ seq }) => !stream.seen.has(seq))
  const added = [...lossOf(dropped_since, lossText(dropped_since)), ...fresh.map((line): Added<T> => ({ kind: 'item', item: itemOf(line) }))]
  return withAdded({ ...stream, seen: new Set([...stream.seen, ...fresh.map(({ seq }) => seq)]) }, added)
}
