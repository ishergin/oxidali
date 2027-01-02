import assert from 'node:assert/strict'
import test from 'node:test'

import { doorsOf, saveView } from '../src/components/save-view.js'

const shut = { isDiscardOpen: false, isSaveOpen: false, label: 'Save' }

test('with no draft there is nothing to save and nothing to discard', () => {
  assert.deepEqual(saveView(doorsOf(false, false), false, 'Save', 0), shut)
  assert.deepEqual(saveView(doorsOf(false, true), false, 'Save', 0), shut)
})

test('a draft the controller would refuse can be discarded and not saved', () => {
  assert.deepEqual(saveView(doorsOf(true, true), false, 'Save', 0), { ...shut, isDiscardOpen: true })
  assert.deepEqual(saveView(doorsOf(true, false), false, 'Save', 0), { ...shut, isDiscardOpen: true, isSaveOpen: true })
})

test('while it is being saved both are shut and the button says what it does', () => {
  assert.deepEqual(saveView(doorsOf(true, false), true, 'Apply', 3), { ...shut, label: 'Applying…' })
})

test('the button counts what it saves', () => {
  assert.equal(saveView(doorsOf(true, false), false, 'Save', 3).label, 'Save (3)')
  assert.equal(saveView(doorsOf(true, false), false, 'Add', 0).label, 'Add')
})
