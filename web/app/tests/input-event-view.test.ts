import assert from 'node:assert/strict'
import test from 'node:test'

import { carriesInputValue, eventCode } from '../src/screens/input-event-view.js'

test('an event code keeps its three hex digits, so codes line up in a column', () => {
  assert.equal(eventCode(0), 'code 0x000')
  assert.equal(eventCode(1), 'code 0x001')
  assert.equal(eventCode(0x2a), 'code 0x02A')
  assert.equal(eventCode(0x1ff), 'code 0x1FF')
})

test('only the two instance types that report a reading carry an input value', () => {
  assert.equal(carriesInputValue('light_sensor'), true)
  assert.equal(carriesInputValue('absolute_input'), true)
  assert.equal(carriesInputValue('occupancy'), false)
  assert.equal(carriesInputValue('push_button'), false)
  assert.equal(carriesInputValue(null), false)
})
