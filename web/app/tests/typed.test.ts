import assert from 'node:assert/strict'
import test from 'node:test'

import { typedNumber, typedOptional, typedTime } from '../src/typed.js'

test('a cleared time is not a time, so it is not taken', () => {
  assert.equal(typedTime(''), null)
  assert.equal(typedTime('23:30'), '23:30')
})

const LEVELS = { min: 1, max: 254 }

test('a number out of its range is refused with the range, never dropped without a word', () => {
  assert.deepEqual(typedNumber('900', LEVELS), { refusal: '900 is not taken: 1 to 254' })
  assert.deepEqual(typedNumber(' 0 ', LEVELS), { refusal: '0 is not taken: 1 to 254' })
  assert.deepEqual(typedNumber('ten', LEVELS), { refusal: 'ten is not taken: 1 to 254' })
  assert.deepEqual(typedNumber('', LEVELS), { refusal: 'a number is needed: 1 to 254' })
})

test('a number within its range is taken whole', () => {
  assert.deepEqual(typedNumber('1', LEVELS), { value: 1 })
  assert.deepEqual(typedNumber('254', LEVELS), { value: 254 })
  assert.deepEqual(typedNumber(' 12.5 ', LEVELS), { value: 13 })
})

test('an emptied field takes the number away only where there may be none', () => {
  assert.deepEqual(typedOptional('', LEVELS), { value: null })
  assert.deepEqual(typedOptional('7', LEVELS), { value: 7 })
  assert.deepEqual(typedOptional('255', LEVELS), { refusal: '255 is not taken: 1 to 254' })
})
