import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonSettings, InputButton } from '../src/api/types.js'
import { BUTTON_TYPES, MODE_CHOICES, buttonAddresses, buttonNote, modeBlock, modeCost, modeWork, pauseText, portModeText, serialText } from '../src/screens/button-view.js'

const button: InputButton = {
  identity: { gtin: '4832543907888', firmware: '1.0', serial: 'DB4B427A90135CE8', hardware: '4.1' },
  port_mode: 'four_keys',
  generation: 7, changed_elsewhere: false,
  presence: { link: 'present', paused_by: null, fallback_armed: true, controllers_group: 31 },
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
  assert.equal(serialText(button.identity.serial), 'DB 4B 42 7A 90 13 5C E8')
})

test('a paused button says why nobody asks it, and any other says nothing', () => {
  const paused = (paused_by: InputButton['presence']['paused_by']) => ({
    ...button,
    presence: { ...button.presence, link: 'paused' as const, paused_by },
  })
  assert.equal(pauseText(paused('standby')), 'standby controller')
  assert.equal(pauseText(paused('quiescent_mode')), 'quiescent mode')
  assert.equal(pauseText(paused('adapter_disabled')), 'the adapter is off')
  assert.equal(pauseText(paused('bus_job')), 'scan or update running')
  assert.equal(pauseText(button), null)
  assert.equal(pauseText(undefined), null)
})

test('a button is read again when its record or its presence moves, not when a key is pressed', () => {
  assert.equal(BUTTON_TYPES.has('ButtonPresenceChangedEvent'), true)
  assert.equal(BUTTON_TYPES.has('InputDeviceChangedEvent'), true)
  assert.equal(BUTTON_TYPES.has('DropNotice'), true, 'a dropped frame may have been either')
  assert.equal(BUTTON_TYPES.has('DaliInputEventObservedEvent'), false)
})

const read = (part: Partial<ButtonSettings>): ButtonSettings => ({
  generation: 1,
  read_at_ms: 1,
  mode: 'spare',
  settings: {
    port_mode: 'four_keys',
    indicators_fitted: true,
    controllers_group: 31,
    encoder_reversed: false,
    transitions_per_detent: 4,
    actions: [],
  },
  ...part,
})

test('the operator chooses one of three modes, and a button without a command of its own cannot be left alone', () => {
  assert.deepEqual(MODE_CHOICES.map(([mode]) => mode), ['events_only', 'spare', 'autonomous'])
  assert.deepEqual([modeBlock('spare', read({})), modeBlock('events_only', read({}))], [null, null])
  assert.match(modeBlock('autonomous', read({})) ?? '', /command of its own/)
  const step = { command: 'off', target: { scope: 'broadcast' as const } }
  const deed = { repeats: false, condition: { kind: 'always' as const }, lit: [step], dark: [] }
  const set = { ...read({}).settings!, actions: [{ instance: 0, gesture: 'short_press', ...deed }] }
  assert.equal(modeBlock('autonomous', read({ settings: set as ButtonSettings['settings'] })), null)
})

test('a button that acts itself is said to send no event, so a press does not find it', () => {
  assert.match(modeWork('autonomous'), /no event.*a press does not find this button: a scan and Identify do/)
  assert.doesNotMatch(modeWork('spare'), /no event/)
  assert.match(modeWork(null), /not said yet/)
})

test('before the button is left to act itself the keys that do less are named', () => {
  assert.match(modeCost('autonomous', []), /^The controller's actions on these keys, and rules started by them, will not run in this mode\.$/)
  assert.match(modeCost('autonomous', ['K1 press', 'K2 hold']), /These do less than before: K1 press, K2 hold\.$/)
  assert.doesNotMatch(modeCost('spare', ['K1 press']), /less/)
})
