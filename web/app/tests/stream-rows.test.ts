import assert from 'node:assert/strict'
import test from 'node:test'

import { type Added, lossOf, RENDER_WINDOW, RING_CAPACITY, type Stream, streamView, withAdded } from '../src/screens/stream-rows.js'

const EMPTY: Stream<number> = { rows: [], lastId: 0 }
const items = (from: number, count: number): Added<number>[] =>
  Array.from({ length: count }, (_, at) => ({ kind: 'item', item: from + at }))
const all = () => true

test('the oldest rows leave a full stream, and the numbers go on', () => {
  const full = withAdded(EMPTY, items(0, RING_CAPACITY))
  const over = withAdded(full, items(RING_CAPACITY, 3))
  assert.equal(over.rows.length, RING_CAPACITY)
  assert.equal(over.rows[0].id, 4)
  assert.equal(over.rows.at(-1)?.id, RING_CAPACITY + 3)
  assert.equal(withAdded(over, []), over)
})

test('a held view keeps its rows over a gap while newer ones are counted', () => {
  const first = withAdded(EMPTY, [...items(0, 5), ...lossOf(2, 'two lost')])
  const held = streamView(first.rows, all, first.lastId)
  const later = streamView(withAdded(first, items(5, 4)).rows, all, first.lastId)
  assert.deepEqual(later.rendered.map(({ id }) => id), held.rendered.map(({ id }) => id))
  assert.equal(held.rendered.length, 6)
  assert.equal(later.newer, 4)
})

test('a filter hides items and never a mark between them', () => {
  const { rows } = withAdded(EMPTY, [...items(0, 4), ...lossOf(1, 'one lost')])
  const { shown } = streamView(rows, (item) => item % 2 === 0, null)
  assert.deepEqual(shown.map(({ kind }) => kind), ['item', 'item', 'mark'])
})

test('only the newest rows are drawn, and the rest are counted', () => {
  const { rows } = withAdded(EMPTY, items(0, RENDER_WINDOW + 7))
  const view = streamView(rows, all, null)
  assert.equal(view.rendered.length, RENDER_WINDOW)
  assert.equal(view.hidden, 7)
})

test('a batch that lost nothing leaves no mark', () => {
  assert.deepEqual(lossOf(0, 'none lost'), [])
})
