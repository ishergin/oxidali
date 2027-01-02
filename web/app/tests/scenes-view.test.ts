import assert from 'node:assert/strict'
import test from 'node:test'

import type { SceneRowState } from '../src/api/types.js'
import { mergedDesired, rowRequest, rowsToSave, withColourMode, withRowEdit } from '../src/screens/scenes-view.js'

const OUT: SceneRowState = {
  included: false,
  power: null,
  level: null,
  color_mode: null,
  color_temperature_kelvin: null,
  xy: null,
  rgb: null,
  waf: null,
}
const WARM: SceneRowState = { ...OUT, included: true, power: 'on', level: 100, color_mode: 'cct', color_temperature_kelvin: 2700 }
const ROWS = [
  { virtual_lamp_id: 1, desired: WARM },
  { virtual_lamp_id: 2, desired: OUT },
]

test('a row edited back to what the scene holds is no edit, and edits of one row add up', () => {
  const once = withRowEdit(new Map(), 1, { level: 120 })
  const twice = withRowEdit(once, 1, { color_temperature_kelvin: 3000 })
  assert.deepEqual([...rowsToSave(twice, ROWS)], [[1, { level: 120, color_temperature_kelvin: 3000 }]])
  const back = withRowEdit(withRowEdit(twice, 1, { level: 100 }), 1, { color_temperature_kelvin: 2700 })
  assert.equal(rowsToSave(back, ROWS).size, 0)
})

test('a lamp ticked and taken out again is no edit, and one taken out of the scene is', () => {
  const ticked = withRowEdit(new Map(), 2, { included: true, power: 'on', level: 254 })
  assert.equal(rowsToSave(ticked, ROWS).size, 1)
  assert.equal(rowsToSave(withRowEdit(ticked, 2, { included: false }), ROWS).size, 0)
  assert.equal(rowsToSave(withRowEdit(new Map(), 1, { included: false }), ROWS).size, 1)
})

test('the request of a row carries its level and only the colour of its mode', () => {
  assert.deepEqual(rowRequest(OUT), { included: false })
  assert.deepEqual(rowRequest(mergedDesired(ROWS[1], { included: true })), { included: true, power: 'on', level: 254 })
  assert.deepEqual(rowRequest(WARM), { included: true, power: 'on', level: 100, color_mode: 'cct', color_temperature_kelvin: 2700 })
  const mixed = { ...WARM, color_mode: 'rgbwaf', rgb: { r: 1, g: 2, b: 3 }, waf: { w: 4, a: 5, f: 6 } }
  assert.deepEqual(rowRequest(mixed), { included: true, power: 'on', level: 100, color_mode: 'rgbwaf', rgbwaf: { r: 1, g: 2, b: 3, w: 4, a: 5, f: 6 } })
})

test('a colour mode brings the values it is made of, the held ones first', () => {
  const row = { included: true, power: 'on', level: 100, color_mode: null, color_temperature_kelvin: 2700, rgb: { r: 9, g: 8, b: 7 } } as SceneRowState
  assert.deepEqual(withColourMode(row, null), { color_mode: null })
  assert.deepEqual(withColourMode(row, 'cct'), { color_mode: 'cct', color_temperature_kelvin: 2700 })
  assert.deepEqual(withColourMode(row, 'rgb'), { color_mode: 'rgb', rgb: { r: 9, g: 8, b: 7 } })
  assert.deepEqual(withColourMode(row, 'rgbwaf'), { color_mode: 'rgbwaf', rgb: { r: 9, g: 8, b: 7 }, waf: { w: 0, a: 0, f: 0 } })
  assert.deepEqual(withColourMode(row, 'xy'), { color_mode: 'xy', xy: { x: 0, y: 0 } })
})
