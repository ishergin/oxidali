import assert from 'node:assert/strict'
import test from 'node:test'

import { LEVEL_MAX, lightShare, steppedLevel } from '../src/format.js'

test('a level is told as the share of the light a person sees', () => {
  assert.deepEqual([254, 230, 200, 170, 150, 96, 86, 80, 1].map(lightShare), ['100 %', '52 %', '23 %', '10 %', '5.8 %', '1.3 %', '1 %', '0.9 %', '0.1 %'])
})

test('no light is called off, not a tenth of a percent', () => {
  assert.equal(lightShare(0), 'off')
})

const STEP = 16
const LEAST = 85

test('a step down never lights a dark lamp', () => {
  assert.equal(steppedLevel({ power: 'off', level: 0 }, -STEP, LEAST, LEVEL_MAX), null)
  assert.equal(steppedLevel({ power: 'off', level: 200 }, -STEP, LEAST, LEVEL_MAX), null)
  assert.equal(steppedLevel({ power: 'on', level: 0 }, -STEP, LEAST, LEVEL_MAX), null)
})

test('a step down reaches the minimum of the lamp and stays there', () => {
  assert.equal(steppedLevel({ power: 'on', level: 200 }, -STEP, LEAST, LEVEL_MAX), 184)
  assert.equal(steppedLevel({ power: 'on', level: 90 }, -STEP, LEAST, LEVEL_MAX), LEAST)
  assert.equal(steppedLevel({ power: 'on', level: LEAST }, -STEP, LEAST, LEVEL_MAX), null)
  assert.equal(steppedLevel({ power: 'on', level: 10 }, -STEP, 1, LEVEL_MAX), 1)
})

test('a step up lights a dark lamp at its minimum or above, and ends at its maximum', () => {
  assert.equal(steppedLevel({ power: 'off', level: 0 }, STEP, LEAST, LEVEL_MAX), LEAST)
  assert.equal(steppedLevel({ power: 'off', level: 0 }, STEP, 1, LEVEL_MAX), STEP)
  assert.equal(steppedLevel({ power: 'off', level: 200 }, STEP, 1, LEVEL_MAX), STEP)
  assert.equal(steppedLevel({ power: 'on', level: 190 }, STEP, LEAST, 200), 200)
  assert.equal(steppedLevel({ power: 'on', level: 200 }, STEP, LEAST, 200), null)
})

test('an unknown level is no base for a step', () => {
  assert.equal(steppedLevel({ power: 'on', level: null }, STEP, LEAST, LEVEL_MAX), null)
  assert.equal(steppedLevel({ power: 'on', level: null }, -STEP, LEAST, LEVEL_MAX), null)
})

test('a step never goes the other way, when the lamp stands outside its own limits', () => {
  assert.equal(steppedLevel({ power: 'on', level: 60 }, -STEP, LEAST, LEVEL_MAX), null)
  assert.equal(steppedLevel({ power: 'on', level: 230 }, STEP, LEAST, 200), null)
})
