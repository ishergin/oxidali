import assert from 'node:assert/strict'
import test from 'node:test'

import { lightShare } from '../src/format.js'

test('a level is told as the share of the light a person sees', () => {
  assert.deepEqual([254, 230, 200, 170, 150, 96, 86, 80, 1].map(lightShare), ['100 %', '52 %', '23 %', '10 %', '5.8 %', '1.3 %', '1 %', '0.9 %', '0.1 %'])
})

test('no light is called off, not a tenth of a percent', () => {
  assert.equal(lightShare(0), 'off')
})
