import assert from 'node:assert/strict'
import test from 'node:test'

import type { InputButton } from '../src/api/types.js'
import { newcomerCost, newcomerText, replaceBlock, resetBlock } from '../src/screens/button-place-view.js'

const button = (link: InputButton['presence']['link']): InputButton => ({
  identity: { gtin: null, firmware: '1.0', serial: 'DB4B427A90135CE8', hardware: '4.1' },
  port_mode: 'four_keys',
  generation: 7, changed_elsewhere: false,
  presence: { link, paused_by: null, fallback_armed: true, controllers_group: 31 },
})

const row = (short_address: number, name: string | null = null) => ({ short_address, name })

test('a button that answers is not replaced, and one that nobody has asked may be', () => {
  assert.equal(replaceBlock(button('present'), true), 'This button still answers')
  assert.equal(replaceBlock(button('not_answering'), true), null)
  assert.equal(replaceBlock(button(null), true), null)
  assert.match(replaceBlock(undefined, true) ?? '', /not known yet/)
})

test('a button whose settings were never read has nothing to hand over', () => {
  assert.match(replaceBlock(button('not_answering'), false) ?? '', /never read/)
})

test('only a button that answers is reset', () => {
  assert.equal(resetBlock(button('present')), null)
  assert.equal(resetBlock(button(null)), null)
  assert.equal(resetBlock(button('not_answering')), 'This button does not answer')
  assert.match(resetBlock(undefined) ?? '', /not known yet/)
})

test('the new button is named by its address, and what it loses is said before it goes', () => {
  assert.equal(newcomerText(row(6)), 'SA 06')
  assert.equal(newcomerText(row(6, 'spare')), 'SA 06 · spare')
  assert.match(newcomerCost(row(6, 'spare')), /The button “spare” at SA 06 gets the settings .* SA 06 becomes free/)
  assert.match(newcomerCost(row(6)), /The button at SA 06 gets/)
})
