import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonDeed, KeyAction, KeyRow } from '../src/api/types.js'
import {
  actionOf,
  choicesFor,
  deedChoice,
  deedFor,
  deedProblem,
  draftOf,
  hexOf,
  isUnsaved,
  problemOf,
  rgbOf,
  ruleTurnBody,
  saveBody,
  withCommand,
  withRule,
} from '../src/screens/key-form.js'

const lamp = { scope: 'virtual_lamp', adapter_id: 0, id: 1 } as const
const channel = { scope: 'cluster_channel', id: 2 } as const
const group = { scope: 'group', address: 3 } as const
const toggle: KeyAction = { kind: 'toggle', targets: [lamp, channel], level: null }
const off: ButtonDeed = { repeats: false, condition: { kind: 'always' }, lit: [{ command: 'off', target: group }], dark: [] }
const held: KeyRow = {
  instance: 0,
  gesture: 'short_press',
  action: toggle,
  events_ready: true,
  without_controller: { same: true, simpler: false, action: off },
  rules: [],
}

test('another action keeps the lamps it can keep', () => {
  assert.deepEqual(actionOf('off', toggle), { kind: 'off', targets: [lamp, channel] })
  assert.deepEqual(actionOf('scene', toggle), { kind: 'scene', targets: [lamp], scene: 0 })
  assert.equal(actionOf('none', toggle), null)
})

test('dimming is offered only for a hold', () => {
  const offered = (gesture: string) => choicesFor(gesture).some(([kind]) => kind === 'dim')
  assert.deepEqual([offered('short_press'), offered('long_press_start')], [false, true])
})

test('a form that says too little names what is missing', () => {
  assert.equal(problemOf(toggle), null)
  assert.equal(problemOf({ ...toggle, targets: [] }), 'Pick a lamp.')
  assert.match(problemOf({ kind: 'next_scene', targets: [], scenes: [1] }) ?? '', /two scenes/)
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: [{ command: 'max' }], dark: [], repeats: false }
  assert.match(problemOf(list) ?? '', /every command/)
  assert.equal(problemOf({ ...list, lit: [{ command: 'pause', pause_ms: 1 }] }), null)
  assert.match(problemOf({ ...list, lit: [] }) ?? '', /Add a command/)
  assert.equal(deedProblem({ ...off, lit: [{ command: 'raw16', frame: 'FE00' }] }), null)
  assert.match(deedProblem({ ...off, lit: [{ command: 'max' }] }) ?? '', /every command/)
})

test('a draft is unsaved only while it differs from the key', () => {
  const draft = draftOf(held)
  assert.equal(isUnsaved(draft, held), false)
  assert.equal(isUnsaved({ ...draft, action: null }, held), true)
  assert.equal(isUnsaved({ ...draft, same: false }, held), true)
  assert.equal(isUnsaved(draftOf(undefined), undefined), false)
})

test('a save says whether the button follows, and a standard button is sent no part of its own', () => {
  const draft = draftOf(held)
  assert.deepEqual(saveBody(draft, true), { action: toggle, without_controller: { same: true } })
  assert.deepEqual(saveBody({ ...draft, same: false }, true), { action: toggle, without_controller: { same: false, action: off } })
  assert.deepEqual(saveBody(draft, false), { action: toggle })
})

test('commands that depend on nothing are sent as one list', () => {
  const step = { command: 'max', target: lamp }
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: [step], dark: [step], repeats: false }
  assert.deepEqual(saveBody({ action: list, same: true, deed: null }, false).action, { ...list, dark: [] })
  const asked = { ...list, depends_on: lamp }
  assert.deepEqual(saveBody({ action: asked, same: true, deed: null }, false).action, asked)
})

test('an action that becomes a rule leaves the button what it does alone', () => {
  assert.deepEqual(ruleTurnBody(held), { action: null, without_controller: { same: false, action: off } })
  assert.deepEqual(ruleTurnBody({ ...held, without_controller: null }), { action: null })
  assert.equal(withRule('', 'rule "a" {}\n'), 'rule "a" {}\n')
  assert.equal(withRule('rule "b" {}\n\n', 'rule "a" {}\n'), 'rule "b" {}\n\nrule "a" {}\n')
})

test('another command keeps the lamp and takes the operand of its own', () => {
  const step = { command: 'level', target: lamp, level: 9 }
  assert.deepEqual(withCommand(step, 'off', undefined), { command: 'off', target: lamp })
  assert.deepEqual(withCommand(step, 'scene', undefined), { command: 'scene', target: lamp, scene: 0 })
  assert.deepEqual(withCommand(step, 'pause', undefined), { command: 'pause', pause_ms: 500 })
  assert.deepEqual(withCommand({ command: 'pause', pause_ms: 5 }, 'max', channel), { command: 'max', target: channel })
})

test('what the button does alone changes its kind and keeps its lamps', () => {
  assert.equal(deedChoice(off), 'off')
  const toggled = deedFor('toggle', off)
  assert.deepEqual(toggled?.condition, { kind: 'lamp', target: group })
  assert.deepEqual(toggled?.dark, [{ command: 'last_active', target: group }])
  assert.deepEqual(deedFor('commands', off), off)
  assert.deepEqual(deedFor('commands', toggled), toggled, 'both branches stay')
  assert.equal(deedFor('none', off), null)
  assert.equal(deedChoice(deedFor('on', null)), 'on')
})

test('a colour is three channels that never carry the mask', () => {
  assert.deepEqual(rgbOf('#ff8000'), [254, 128, 0])
  assert.equal(hexOf([254, 128, 0]), '#fe8000')
})
