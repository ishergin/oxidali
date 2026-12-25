import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import type { ButtonDeed } from '../src/api/types.js'
import { type Sent, channelLevel, sentBy, sentRows, timeTaken } from '../src/screens/key-sent.js'

interface Half {
  lit: Sent
  dark: Sent | null
}

interface Row {
  deed: ButtonDeed
  group: number | null
  sent: Half
  back: Half | null
}

const CLOSE_MS = 3
const rows = JSON.parse(readFileSync('tests/fixtures/button-frames.json', 'utf8')) as Row[]

function check(deed: ButtonDeed, group: number | null, held: Half) {
  for (const [lit, wanted] of [[true, held.lit], [false, held.dark]] as const) {
    if (wanted === null) continue
    const sent = sentBy(deed, group, lit)
    assert.deepEqual(sent.frames, wanted.frames)
    assert.ok(Math.abs(sent.ms - wanted.ms) <= CLOSE_MS, `${sent.frames}: ${sent.ms} ms, the button took ${wanted.ms}`)
  }
}

test('the frames shown are the frames a real button sent, and they take the time it took', () => {
  assert.ok(rows.length > 0)
  for (const { deed, group, sent, back } of rows) {
    check(deed, group, sent)
    if (deed.back && back) check(deed.back, group, back)
  }
})

test('a question splits the frames in two, and a knob splits them by its way', () => {
  const whens = (deed: ButtonDeed) => sentRows(deed, null).map(({ when }) => when)
  const [asking, turning] = [rows.find(({ deed }) => deed.condition.kind === 'lamp' && !deed.back), rows.find(({ deed }) => deed.back)]
  assert.deepEqual(whens(rows[0].deed), [null])
  assert.deepEqual(whens(asking!.deed), ['if it is on', 'if it is off'])
  assert.deepEqual(whens(turning!.deed), ['clockwise, if it is on', 'clockwise, if it is off', 'counter-clockwise'])
})

test('a colour goes to the lamps as the levels of its channels, and a dark one is never silently off', () => {
  assert.deepEqual([0, 1, 17, 18, 40, 120, 200, 254, 255].map(channelLevel), [0, 1, 1, 2, 5, 48, 147, 252, 254])
})

test('a time is said in round figures', () => {
  assert.deepEqual([14, 57, 432, 1264].map(timeTaken), ['about 10 ms', 'about 60 ms', 'about 430 ms', 'about 1.3 s'])
})
