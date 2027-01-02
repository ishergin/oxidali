import assert from 'node:assert/strict'
import test from 'node:test'

import { DOUBLE_CLICK_MS, nextTap } from '../src/components/confirm-tap.js'

test('a double click is one press: it arms the button and does not act', () => {
  const first = nextTap(null, 'delete')
  for (const sinceTapMs of [0, 90, 400, DOUBLE_CLICK_MS]) {
    assert.deepEqual(nextTap(first.armed, 'delete', sinceTapMs), { armed: 'delete', act: false }, `${sinceTapMs} ms`)
  }
})

test('the press after a double click is the second one', () => {
  const double = nextTap(nextTap(null, 'delete').armed, 'delete', 90)
  assert.deepEqual(nextTap(double.armed, 'delete', DOUBLE_CLICK_MS + 1), { armed: null, act: true })
})

test('a quick press on another button arms that one', () => {
  assert.deepEqual(nextTap<string>('delete', 'unbind', 90), { armed: 'unbind', act: false })
})
