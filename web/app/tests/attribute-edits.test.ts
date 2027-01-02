import assert from 'node:assert/strict'
import test from 'node:test'

import { ATTRIBUTE_EDITS, type AttributeField, attributeRequest, attributesToSave } from '../src/screens/attribute-edits.js'

const held = (values: Partial<Record<AttributeField, string>>) => (field: AttributeField) => values[field] ?? ''

test('a field typed back to what the gear holds is no edit, and one not read on this tab stays', () => {
  assert.deepEqual(attributesToSave({ fade_rate: '7', min_level: '90' }, held({ fade_rate: '7' })), { min_level: '90' })
})

test('a field being cleared is kept on the screen but is nothing to write', () => {
  const edits = attributesToSave({ min_level: '' }, held({ min_level: '85' }))
  assert.deepEqual(edits, { min_level: '' })
  assert.equal(ATTRIBUTE_EDITS.isEmpty(edits), true)
  assert.equal(ATTRIBUTE_EDITS.isEmpty({ ...edits, max_level: '200' }), false)
  assert.deepEqual(attributeRequest({ ...edits, max_level: '200' }), { body: { max_level: 200 } })
})

test('a request that cannot be written says why', () => {
  assert.deepEqual(attributeRequest({ fade_rate: 'fast' }), { why: 'fade_rate: not a number' })
  assert.deepEqual(attributeRequest({ min_level: '200', max_level: '100' }), { why: 'Arc levels: min above max' })
  assert.deepEqual(attributeRequest({ tc_coolest_mirek: '400', tc_warmest_mirek: '300' }), { why: 'Tc limits: cool end above warm end' })
})
