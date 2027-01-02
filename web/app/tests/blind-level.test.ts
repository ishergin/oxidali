import assert from 'node:assert/strict'
import test from 'node:test'

import { type BlindEvent, blindStep, UNTOUCHED } from '../src/components/blind-level.js'

function sent(...events: BlindEvent[]): boolean[] {
  let touch = UNTOUCHED
  return events.map((event) => {
    const step = blindStep(touch, event)
    touch = step.touch
    return step.sends
  })
}

test('Enter on a slider nobody moved sends nothing', () => {
  assert.deepEqual(sent('enter'), [false])
  assert.deepEqual(sent('move', 'leave', 'enter'), [false, false, false])
  assert.deepEqual(sent('press', 'move', 'release', 'enter'), [false, false, true, false])
})

test('with the keyboard every step only moves, and Enter sends once', () => {
  assert.deepEqual(sent('move', 'release', 'move', 'release', 'enter', 'enter'), [false, false, false, false, true, false])
})

test('a drag sends when it is let go', () => {
  assert.deepEqual(sent('press', 'move', 'move', 'release'), [false, false, false, true])
})
