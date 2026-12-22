import assert from 'node:assert/strict'
import test from 'node:test'

import type { InputButton } from '../src/api/types.js'
import { buttonAddresses, buttonNote, portModeText, serialText } from '../src/screens/button-view.js'

const button: InputButton = {
  identity: { gtin: '4832543907888', firmware: '1.0', serial: '001D427A90135CE8', hardware: '4.1' },
  port_mode: 'four_keys',
  generation: 7,
}

test('only the recognised buttons are asked for what they are', () => {
  const rows = [
    { short_address: 0, product: null },
    { short_address: 5, product: 'db4b' as const },
    { short_address: 11, product: 'db4b' as const },
  ]
  assert.deepEqual(buttonAddresses(rows), [5, 11])
})

test('a row says what is wired to the button and which firmware it runs', () => {
  assert.equal(buttonNote(button), '4 keys · 1.0')
})

test('a row leaves out what the button did not say', () => {
  assert.equal(buttonNote({ ...button, port_mode: null }), '1.0')
  const unnamed = { ...button.identity, firmware: null }
  assert.equal(buttonNote({ ...button, identity: unnamed }), '4 keys')
  assert.equal(buttonNote({ ...button, port_mode: null, identity: unnamed }), null)
})

test('each port mode has its own words', () => {
  assert.equal(portModeText('encoder_and_two_keys'), 'Knob + 2 keys')
  assert.equal(portModeText('encoder_with_push_and_key'), 'Knob with push + key')
  assert.equal(portModeText(null), null)
})

test('a serial number is written by bytes, as on the label', () => {
  assert.equal(serialText(button.identity.serial), '00 1D 42 7A 90 13 5C E8')
  assert.equal(serialText(null), null)
})
