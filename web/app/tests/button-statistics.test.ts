import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonCounters, ButtonStatistics } from '../src/api/types.js'
import { countGroups, countText, countedMs, noCounters } from '../src/screens/button-statistics-view.js'

const quiet: ButtonCounters = {
  received: { frames: 1, commands: 2, queries: 3 },
  sent: { frames: 22, answers: 4, events: 5, commands: 6, queries: 7 },
  trouble: { lost: 0, repeated: 0, collisions: 0, yielded: 0 },
  discarded: { events: 0, actions: 0 },
  controller: { answers: 8, silences: 0 },
  actions_executed: 9,
}

const read = (change: Partial<ButtonStatistics>): ButtonStatistics => ({
  read_at_ms: 10_000,
  supported: true,
  counted_s: 6,
  counting_since_ms: 3_900,
  counters: quiet,
  ...change,
})

const rows = (counters: ButtonCounters) => countGroups(counters).flatMap((group) => group.rows)
const explained = (counters: ButtonCounters) => rows(counters).filter((row) => row.meaning !== null).map((row) => row.name)

test('every counter is shown once and under its own name', () => {
  const each: ButtonCounters = {
    received: { frames: 1, commands: 2, queries: 3 },
    sent: { frames: 4, answers: 5, events: 6, commands: 7, queries: 8 },
    trouble: { lost: 9, repeated: 10, collisions: 11, yielded: 12 },
    discarded: { events: 13, actions: 14 },
    controller: { answers: 15, silences: 16 },
    actions_executed: 17,
  }
  assert.deepEqual(Object.fromEntries(rows(each).map((row) => [row.name, row.value])), {
    'Controller answered': 15,
    'Controller was silent': 16,
    'Done by the button itself': 17,
    'Events never sent': 13,
    'Own actions dropped': 14,
    'Transmissions cut short': 9,
    'Sent again': 10,
    Collisions: 11,
    'Gave way': 12,
    'Frames heard': 1,
    'Commands to this button': 2,
    'Questions to this button': 3,
    'Frames sent': 4,
    Events: 6,
    Answers: 5,
    'Commands to lamps': 7,
    Questions: 8,
  })
})

test('only a bad figure is explained, and each by itself', () => {
  assert.deepEqual(explained(quiet), [])
  assert.deepEqual(explained({ ...quiet, controller: { answers: 8, silences: 1 } }), ['Controller was silent'])
  assert.deepEqual(explained({ ...quiet, discarded: { events: 1, actions: 0 } }), ['Events never sent'])
  assert.deepEqual(explained({ ...quiet, discarded: { events: 0, actions: 1 } }), ['Own actions dropped'])
  assert.deepEqual(explained({ ...quiet, trouble: { ...quiet.trouble, lost: 1 } }), ['Transmissions cut short'])
})

test('the words of a dropped action do not say that nothing happened', () => {
  const dropped = rows({ ...quiet, discarded: { events: 0, actions: 1 } }).find((row) => row.name === 'Own actions dropped')
  assert.match(dropped?.meaning ?? '', /controller that heard the event still did its work/)
  assert.match(dropped?.hint ?? '', /left unfinished/)
})

test('a full counter says that it stopped', () => {
  assert.equal(countText(0), '0')
  assert.equal(countText(999), '999')
  assert.equal(countText(1_234_567), '1 234 567')
  assert.equal(countText(0xfffffffe), '4 294 967 294')
  assert.equal(countText(0xffffffff), '4 294 967 295 or more')
})

test('how long it counted is what the button said, whatever the clock of the controller', () => {
  assert.equal(countedMs(read({})), 6_000)
  assert.equal(countedMs(read({ counting_since_ms: null })), 6_000)
  assert.equal(countedMs(read({ counted_s: 0 })), 0)
  assert.equal(countedMs(read({ counted_s: null })), null)
})

test('a button never read, a button that cannot count and a counting one are told apart', () => {
  assert.equal(noCounters(read({})), null)
  assert.match(noCounters(read({ supported: null, counters: null })) ?? '', /not been read yet/)
  assert.match(noCounters(read({ supported: false, counters: null })) ?? '', /does not count/)
  assert.equal(noCounters(null), 'Loading the counters…')
})
