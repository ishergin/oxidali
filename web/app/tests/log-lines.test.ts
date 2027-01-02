import assert from 'node:assert/strict'
import test from 'node:test'

import { type LogLine, type LogStream, NO_LOG, RESTARTED, withLogBatch } from '../src/screens/log-lines.js'

const NOON = Date.UTC(2027, 0, 2, 12)
const SECOND = 1000

const line = (seq: number, ts_ms: number, text = `line ${seq}`): LogLine => ({ seq, ts_ms, level: 'warn', target: 'dali2rust', text })
const lines = (from: number, to: number, start: number, text?: string) =>
  Array.from({ length: to - from + 1 }, (_, at) => line(from + at, start + at * 10, text))
const heard = (stream: LogStream<string>, batch: LogLine[], dropped_since = 0) =>
  withLogBatch(stream, { dropped_since, lines: batch }, ({ text }) => text)
const told = ({ rows }: LogStream<string>) =>
  rows.map((row) => (row.kind === 'item' ? row.item : row.text === RESTARTED.text ? 'restart' : row.text.split(' —')[0]))

test('the lines of a new start are shown although their numbers were seen', () => {
  const before = heard(NO_LOG, lines(0, 9, NOON))
  const after = heard(before, [line(0, NOON + 20 * SECOND, 'boot'), line(1, NOON + 21 * SECOND, 'network up')])
  assert.deepEqual(told(after).slice(-3), ['restart', 'boot', 'network up'])
  assert.equal(after.rows.length, 13)
})

test('a start whose clock is not set yet is a restart as well', () => {
  const before = heard(NO_LOG, lines(300, 340, NOON))
  const after = heard(before, [line(310, 1500, 'boot'), line(311, 1600, 'eth up')])
  assert.deepEqual(told(after).slice(-3), ['restart', 'boot', 'eth up'])
})

test('a start that stops short of the numbers still on the page is a restart by the ring alone', () => {
  const before = heard(NO_LOG, lines(1000, 1010, NOON))
  assert.deepEqual(told(heard(before, [line(3, NOON - SECOND, 'boot')])).slice(-2), ['restart', 'boot'])
})

test('a number never seen is of a new start when its time comes after the numbers above it', () => {
  const before = heard(NO_LOG, lines(3, 5, NOON))
  assert.deepEqual(told(heard(before, [line(0, NOON + 9 * SECOND, 'boot')])).slice(-2), ['restart', 'boot'])
  assert.deepEqual(told(heard(before, [line(0, NOON - SECOND, 'missed')])).slice(-1), ['missed'])
})

test('a replay of the ring after a reconnect repeats nothing and is no restart', () => {
  const ring = lines(20, 60, NOON)
  const once = heard(NO_LOG, ring)
  const again = heard(once, [...ring, line(61, NOON + SECOND)])
  assert.deepEqual(told(again), [...told(once), 'line 61'])
})

test('lines the socket lost are taken from the replay, without a restart', () => {
  const held = heard(heard(NO_LOG, lines(0, 9, NOON)), lines(20, 29, NOON + 200))
  const filled = heard(held, lines(0, 29, NOON))
  assert.equal(told(filled).includes('restart'), false)
  assert.equal(filled.rows.length, 30)
})

test('lines lost around a clock set back are taken from the replay, without a restart', () => {
  const ring = [...lines(0, 4, NOON), ...lines(5, 14, NOON + 9 * SECOND), ...lines(15, 29, NOON + 2 * SECOND)]
  for (const lost of [[10, 12], [13, 17], [20, 24]]) {
    const isHeld = ({ seq }: LogLine) => seq < lost[0] || seq > lost[1]
    const filled = heard(heard(NO_LOG, ring.filter(isHeld)), ring)
    assert.equal(told(filled).includes('restart'), false, `lost ${lost}`)
    assert.equal(filled.rows.length, 30)
  }
})

test('a loss is told before the lines that follow it, and after the restart that caused it', () => {
  const before = heard(NO_LOG, lines(0, 1, NOON))
  assert.deepEqual(told(heard(before, [line(2, NOON + SECOND)], 7)).slice(-2), ['7 line(s) dropped', 'line 2'])
  assert.deepEqual(told(heard(before, [line(0, NOON + 9 * SECOND, 'boot')], 7)).slice(-3), ['restart', '7 line(s) dropped', 'boot'])
  assert.deepEqual(told(heard(before, [], 7)).slice(-1), ['7 line(s) dropped'])
})

test('every row has a number of its own, growing over a restart', () => {
  const before = heard(NO_LOG, lines(0, 9, NOON), 3)
  const ids = heard(before, lines(0, 4, NOON + 60 * SECOND, 'boot')).rows.map(({ id }) => id)
  assert.deepEqual(ids, [...new Set(ids)].sort((a, b) => a - b))
})
