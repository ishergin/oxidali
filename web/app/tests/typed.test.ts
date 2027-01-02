import assert from 'node:assert/strict'
import test from 'node:test'

import { typedTime } from '../src/typed.js'

test('a cleared time is not a time, so it is not taken', () => {
  assert.equal(typedTime(''), null)
  assert.equal(typedTime('23:30'), '23:30')
})
