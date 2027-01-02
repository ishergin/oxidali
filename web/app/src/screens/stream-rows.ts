import { anchorIndex, windowBounds } from './follow-scroll.js'

export const RING_CAPACITY = 2000
export const RENDER_WINDOW = 400

export interface Mark {
  kind: 'mark'
  text: string
  isLoss: boolean
}

export type Added<T> = { kind: 'item'; item: T } | Mark
export type StreamRow<T> = Added<T> & { id: number }

export interface Stream<T> {
  rows: readonly StreamRow<T>[]
  lastId: number
}

export const lossOf = (lost: number, text: string): Mark[] => (lost > 0 ? [{ kind: 'mark', text, isLoss: true }] : [])

export function withAdded<T, S extends Stream<T>>(stream: S, added: readonly Added<T>[]): S {
  if (added.length === 0) return stream
  const fresh = added.map((row, at) => ({ ...row, id: stream.lastId + 1 + at }))
  return { ...stream, rows: [...stream.rows, ...fresh].slice(-RING_CAPACITY), lastId: stream.lastId + added.length }
}

export interface StreamView<T> {
  shown: readonly StreamRow<T>[]
  rendered: readonly StreamRow<T>[]
  hidden: number
  newer: number
}

export function streamView<T>(rows: readonly StreamRow<T>[], isShown: (item: T) => boolean, anchor: number | null): StreamView<T> {
  const shown = rows.filter((row) => row.kind !== 'item' || isShown(row.item))
  const held = anchorIndex(shown.map(({ id }) => id), anchor)
  const { start, end, newer } = windowBounds(shown.length, held, RENDER_WINDOW)
  return { shown, rendered: shown.slice(start, end), hidden: start, newer }
}
