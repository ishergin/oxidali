import assert from 'node:assert/strict'
import test from 'node:test'

import { type Sent, sendLine } from '../src/last-sent.js'

const PRESS = 1 << 1
const LONG_PRESS = 1 << 4

function device(stored: number) {
  const ends: (() => void)[] = []
  const written: number[] = []
  const shown: (Sent<number> | null)[] = []
  const line = sendLine<number>((sent) => shown.push(sent))
  const write = (value: number) => {
    written.push(value)
    return new Promise<void>((resolve, reject) => ends.push(value < 0 ? () => reject(new Error('409')) : resolve))
  }
  const toggle = (bit: number) => line.send(line.base(stored) ^ bit, write)
  return { line, ends, written, shown, toggle, write, stored }
}

test('a second bit changed before the first is written carries the first', async () => {
  const { ends, written, toggle } = device(0)
  const first = toggle(PRESS)
  const second = toggle(LONG_PRESS)
  assert.deepEqual(written, [PRESS, PRESS | LONG_PRESS])
  ends.forEach((end) => end())
  await Promise.all([first, second])
})

test('what was sent stays on the screen until the last write ends, not the first', async () => {
  const { line, ends, shown, toggle } = device(0)
  const first = toggle(PRESS)
  const second = toggle(LONG_PRESS)
  ends[0]()
  await first
  assert.deepEqual(shown.at(-1), { value: PRESS | LONG_PRESS })
  assert.equal(line.base(0), PRESS | LONG_PRESS)
  ends[1]()
  await second
  assert.equal(shown.at(-1), null)
  assert.equal(line.base(7), 7)
})

test('a refused write gives the field back to what the device reads', async () => {
  const { line, ends, shown, write } = device(3)
  const refused = line.send(-1, write)
  ends[0]()
  await refused
  assert.equal(shown.at(-1), null)
  assert.equal(line.base(3), 3)
})
