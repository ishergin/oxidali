import type { LogLevel } from '../api/types.js'
import { type Added, lossOf, type Mark, type Stream, withAdded } from './stream-rows.js'

const DEVICE_RING_LINES = 256
const ORDER_SLACK_MS = 1000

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

export const RESTARTED: Mark = { kind: 'mark', text: 'The controller restarted: its log begins again', isLoss: false }

type Boot = ReadonlyMap<number, LogLine>

export interface LogStream<T> extends Stream<T> {
  boot: Boot
}

export const NO_LOG: LogStream<never> = { rows: [], lastId: 0, boot: new Map() }

const isSameLine = (a: LogLine, b: LogLine) => a.ts_ms === b.ts_ms && a.text === b.text && a.target === b.target

const isNotAfter = (a: LogLine | undefined, b: LogLine | undefined) => !a || !b || a.ts_ms <= b.ts_ms + ORDER_SLACK_MS

function fitsItsPlace(line: LogLine, boot: Boot): boolean {
  const seqs = [...boot.keys()]
  const below = boot.get(Math.max(...seqs.filter((seq) => seq < line.seq)))
  const above = boot.get(Math.min(...seqs.filter((seq) => seq > line.seq)))
  const fits = [isNotAfter(below, line), isNotAfter(line, above)]
  const isClockSetBack = !isNotAfter(below, above)
  return isClockSetBack ? fits.includes(true) : !fits.includes(false)
}

function isOfNewBoot(line: LogLine, boot: Boot): boolean {
  const newest = Math.max(...boot.keys())
  if (line.seq > newest) return false
  const held = boot.get(line.seq)
  if (held) return !isSameLine(held, line)
  return line.seq <= newest - DEVICE_RING_LINES || !fitsItsPlace(line, boot)
}

function withLine(boot: Boot, line: LogLine): Boot {
  const oldest = Math.max(line.seq, ...boot.keys()) - DEVICE_RING_LINES
  return new Map([...boot, [line.seq, line] as const].filter(([seq]) => seq > oldest))
}

const lossText = (lost: number) => `${lost} line(s) dropped — the ring filled faster than the socket drained it`

export function withLogBatch<T>(stream: LogStream<T>, { dropped_since, lines }: LogBatch, itemOf: (line: LogLine) => T): LogStream<T> {
  let boot = stream.boot
  const added: Added<T>[] = []
  for (const line of lines) {
    if (isOfNewBoot(line, boot)) {
      boot = new Map()
      added.push(RESTARTED)
    }
    if (boot.has(line.seq)) continue
    boot = withLine(boot, line)
    added.push({ kind: 'item', item: itemOf(line) })
  }
  added.splice(added[0] === RESTARTED ? 1 : 0, 0, ...lossOf(dropped_since, lossText(dropped_since)))
  return withAdded({ ...stream, boot }, added)
}
