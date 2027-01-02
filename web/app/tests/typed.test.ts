import assert from 'node:assert/strict'
import test from 'node:test'

import { keypadFor, PORTS, SHARES, typedDecimal, typedNumber, typedOptional, typedTime } from '../src/typed.js'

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
  assert.deepEqual(typedNumber(' 12 ', LEVELS), { value: 12 })
})

test('a comma or a point in a whole number is refused in words, never rounded away', () => {
  for (const raw of ['12.5', '12,5', '12,0', '12.000']) {
    assert.deepEqual(typedNumber(raw, LEVELS), { refusal: `${raw} is not taken: a whole number, 1 to 254` })
  }
  for (const raw of ['47,830', '47,000', '1,883', '1.883']) {
    assert.deepEqual(typedNumber(raw, PORTS), { refusal: `${raw} is not taken: a whole number, 1 to 65535` })
  }
})

test('a fraction keeps its decimals, with a comma as well as with a point', () => {
  assert.deepEqual(typedDecimal('0,3127', SHARES), { value: 0.3127 })
  assert.deepEqual(typedDecimal('1', SHARES), { value: 1 })
  assert.deepEqual(typedDecimal('1.01', SHARES), { refusal: '1.01 is not taken: 0 to 1' })
  assert.deepEqual(typedDecimal('', SHARES), { refusal: 'a number is needed: 0 to 1' })
})

test('a port is a whole number of its range', () => {
  assert.deepEqual(typedNumber('47810', PORTS), { value: 47_810 })
  for (const raw of ['0', '65536', '12a']) assert.deepEqual(typedNumber(raw, PORTS), { refusal: `${raw} is not taken: 1 to 65535` }, raw)
})

test('an emptied field takes the number away only where there may be none', () => {
  assert.deepEqual(typedOptional('', LEVELS), { value: null })
  assert.deepEqual(typedOptional('7', LEVELS), { value: 7 })
  assert.deepEqual(typedOptional('255', LEVELS), { refusal: '255 is not taken: 1 to 254' })
})

test('a keypad of digits is asked for only where no number is negative', () => {
  assert.equal(keypadFor(PORTS), 'numeric')
  assert.equal(keypadFor(SHARES, 'decimal'), 'decimal')
  assert.equal(keypadFor({ min: -1, max: 1 }), 'text')
})
