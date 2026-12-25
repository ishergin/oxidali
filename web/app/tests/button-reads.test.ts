import assert from 'node:assert/strict'
import test from 'node:test'

import type { InputButton } from '../src/api/types.js'
import {
  NO_BUTTONS,
  type Reading,
  type ReadingPorts,
  askBlock,
  buttonReader,
  readButtons,
  readingLine,
  wasNotRead,
} from '../src/screens/button-reads.js'

function button(serial: string): InputButton {
  return {
    identity: { gtin: null, firmware: '1.0', serial, hardware: null },
    port_mode: 'four_keys',
    generation: 1, changed_elsewhere: false,
    presence: { link: 'present', paused_by: null, fallback_armed: true, controllers_group: 31 },
  }
}

const old = button('OLD')
const fresh = button('NEW')
const current = () => false
const refuse = (status: number) => () => Promise.reject(Object.assign(new Error('refused'), { status }))

test('each address is asked and answers for itself', async () => {
  const read = await readButtons([2, 5], NO_BUTTONS, async (short) => (short === 2 ? old : fresh), current)
  assert.deepEqual([...read], [[2, old], [5, fresh]])
})

test('a refused or lost read keeps what was known', async () => {
  const held = new Map([[2, old]])
  assert.deepEqual([...(await readButtons([2], held, refuse(503), current))], [[2, old]])
  assert.deepEqual([...(await readButtons([2], held, () => Promise.reject(new TypeError('offline')), current))], [[2, old]])
})

test('a device that is no longer a button is dropped', async () => {
  const read = await readButtons([2], new Map([[2, old]]), refuse(404), current)
  assert.deepEqual([...read], [])
})

test('a superseded round stops asking', async () => {
  const asked: number[] = []
  const ask = async (short: number) => {
    asked.push(short)
    return fresh
  }
  await readButtons([2, 5, 7], NO_BUTTONS, ask, () => asked.length > 0)
  assert.deepEqual(asked, [2])
})

const linked = (link: InputButton['presence']['link']): InputButton => ({ ...old, presence: { ...old.presence, link } })

test('a button is asked once it is known, and not while it is silent or left alone', () => {
  const paused = linked('paused')
  assert.equal(askBlock({ ...paused, presence: { ...paused.presence, paused_by: 'standby' } }), 'The button is not asked now: standby controller')
  assert.equal(askBlock(linked(null)), null)
  assert.match(askBlock(undefined) ?? '', /not known yet/)
  assert.equal(askBlock(linked('not_answering')), 'The button does not answer')
  assert.equal(askBlock(linked('present')), null)
})

test('a reading says that it runs, when it was, and why it failed', () => {
  const now = Date.now()
  assert.equal(readingLine('asking', now), 'Reading from the button…')
  assert.equal(readingLine('idle', null), 'Never read')
  assert.match(readingLine('idle', now), /^Read from the button /)
  assert.equal(readingLine({ failed: 'no answer', since: null }, null), 'Not read: no answer.')
  assert.match(readingLine({ failed: 'no answer', since: null }, now), /^Not read: no answer\. Shown as it was /)
})

function reading(ask: ReadingPorts['ask']) {
  const shown: Reading[] = []
  let reloads = 0
  const reload = async () => void reloads++
  const reader = buttonReader(() => ({ ask, reload, now: () => 1_000, show: (one) => shown.push(one) }))
  return { reader, shown, reloads: () => reloads }
}

test('a reading runs, brings the copy and ends quietly, or says why it gave nothing', async () => {
  const good = reading(async () => null)
  await good.reader.read()
  assert.deepEqual([good.shown, good.reloads()], [['asking', 'idle'], 1])
  const bad = reading(async () => 'no answer')
  await bad.reader.read()
  assert.deepEqual([bad.shown, bad.reloads()], [['asking', { failed: 'no answer', since: 1_000 }], 1])
})

test('a reading nobody waits for any more says nothing and is not repeated', async () => {
  let end = (_: string | null) => {}
  let wanted = () => true
  const { reader, shown, reloads } = reading((still) => {
    wanted = still
    return new Promise((done) => (end = done))
  })
  const left = reader.read()
  assert.equal(wanted(), true)
  reader.leave()
  assert.equal(wanted(), false)
  end('no answer')
  await left
  assert.deepEqual([shown, reloads()], [['asking', 'idle'], 0])
})

test('a second reading takes over from the first', async () => {
  const ends: ((why: string | null) => void)[] = []
  const { reader, shown } = reading(() => new Promise((done) => ends.push(done)))
  const first = reader.read()
  const second = reader.read()
  ends[1](null)
  await second
  ends[0]('no answer')
  await first
  assert.deepEqual(shown, ['asking', 'asking', 'idle'])
})

test('a failure is forgotten once the copy is newer than it', () => {
  const failed = { failed: 'no answer', since: 1_000 }
  assert.equal(wasNotRead(failed, null), 'no answer')
  assert.equal(wasNotRead(failed, 900), 'no answer')
  assert.equal(wasNotRead(failed, 1_001), null)
  assert.match(readingLine(failed, 1_001), /^Read from the button /)
  assert.equal(wasNotRead('asking', 900), null)
})
