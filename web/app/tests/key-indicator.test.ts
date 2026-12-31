import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterRecordItem, KeyAction, KeyRow, KeyTarget, RuleJson } from '../src/api/types.js'
import {
  EVERY_LAMP,
  ONLY_THIS_KEY,
  bodyFor,
  bothLightIt,
  brightnessText,
  channelAmong,
  followed,
  gestureWithLamps,
  hasNoLeds,
  lightHint,
  rulesOnTheIndicator,
  sameOnEvery,
  shareChoices,
  shownText,
  silentText,
} from '../src/screens/key-indicator-view.js'

const KITCHEN: KeyTarget = { scope: 'group', adapter_id: 0, id: 3 }
const LAMP: KeyTarget = { scope: 'virtual_lamp', adapter_id: 0, id: 1 }
const HALL: KeyTarget = { scope: 'cluster_channel', id: 2 }
const toggle = (...targets: KeyTarget[]): KeyAction => ({ kind: 'toggle', targets, level: null })
const row = (gesture: string, action: KeyAction | null): KeyRow => ({
  instance: 1,
  gesture,
  action,
  room: null,
  master: null,
  events_ready: true,
  without_controller: null,
  rules: [],
})

test('an indicator follows the lamps of the action, the ones it depends on first', () => {
  assert.deepEqual(followed(null), [])
  assert.deepEqual(followed(toggle(KITCHEN, LAMP)), [KITCHEN, LAMP])
  assert.deepEqual(followed({ kind: 'all_off' }), [EVERY_LAMP])
  assert.deepEqual(followed({ kind: 'next_scene', targets: [], scenes: [1] }), [EVERY_LAMP])
  const step = (target: KeyTarget) => ({ command: 'off', target }) as Extract<KeyAction, { kind: 'commands' }>['lit'][number]
  const commands: KeyAction = { kind: 'commands', depends_on: LAMP, lit: [step(KITCHEN), step(LAMP)], dark: [step(KITCHEN)], repeats: false }
  assert.deepEqual(followed(commands), [LAMP, KITCHEN])
  assert.equal(channelAmong(followed(toggle(KITCHEN, HALL))), 2)
  assert.equal(channelAmong(followed({ kind: 'all_off' })), null)
})

test('the light is offered by a gesture that has lamps, and off or an own state by any', () => {
  const key = { instance: 1, rows: [row('short_press', null), row('long_press_start', toggle(KITCHEN))] }
  assert.equal(gestureWithLamps(key, 'short_press'), 'long_press_start')
  assert.deepEqual(bodyFor('light', key, 'short_press'), { mode: 'light', gesture: 'long_press_start' })
  assert.deepEqual(bodyFor('own', key, 'short_press'), { mode: 'own', gesture: 'short_press' })
  assert.deepEqual(bodyFor('none', key, 'short_press'), { mode: 'none' })
  assert.equal(bodyFor('light', { instance: 2, rows: key.rows }, 'short_press'), null)
})

test('the card says what a lit indicator means for this action', () => {
  assert.equal(lightHint(row('short_press', toggle(KITCHEN))), 'Lit means that the next press turns the light off.')
  assert.match(lightHint(row('short_press', toggle(KITCHEN, LAMP))), /The first one whose state is known decides\.$/)
  assert.equal(lightHint(row('short_press', { kind: 'scene', targets: [KITCHEN], scene: 2 })), 'Lit means that the light is on.')
  const led = (verb: 'toggle' | 'on') => ({ ...row('short_press', { kind: 'commands', depends_on: KITCHEN, lit: [], dark: [], repeats: false }), room: { room_id: 1, verb } })
  assert.equal(lightHint(led('toggle')), 'Lit means that the next press turns the light off.')
  assert.equal(lightHint(led('on')), 'Lit means that the light is on.')
  const turns = (verb: 'toggle' | 'on') => lightHint({ ...led(verb), room: null, master: { master_id: 1, verb } })
  assert.deepEqual([turns('toggle'), turns('on')], [lightHint(led('toggle')), lightHint(led('on'))])
  assert.deepEqual([true, false, null].map(shownText), ['lit now', 'dark now', 'not known yet'])
})

test('a switch is offered by its name, and one that is gone stays visible', () => {
  const movie = { number: 4, name: 'Movie mode' } as ClusterRecordItem
  assert.deepEqual(shareChoices([movie], 4), [
    [ONLY_THIS_KEY, 'nothing, only this key'],
    ['4', 'switch «Movie mode»'],
  ])
  assert.deepEqual(shareChoices([movie], 5).at(-1), ['5', 'channel 5, no such switch now'])
  assert.equal(shareChoices([], undefined).length, 1)
})

test('a node that does not answer is named, and what it means', () => {
  assert.equal(silentText([]), null)
  assert.equal(silentText([2]), 'Node 2 does not answer: its lamps do not count until it is back.')
  assert.equal(silentText([2, 5]), 'Nodes 2, 5 do not answer: their lamps do not count until they are back.')
})

test('a rule that lights the same indicator is found at any depth, a switched-off one is not', () => {
  const input = { adapter_id: 0, device_short_address: 5, instance_number: 1 }
  const rule = (name: string, actions: unknown[], enabled = true) => ({ name, enabled, actions }) as RuleJson
  const lights = { kind: 'input_feedback_on', input }
  const rules = [
    rule('guests', [lights]),
    rule('evening', [{ kind: 'choose', branches: [{ actions: [{ ...lights, kind: 'input_feedback_off' }] }] }]),
    rule('other key', [{ kind: 'input_feedback_on', input: { ...input, instance_number: 2 } }]),
    rule('asleep', [lights], false),
    rule('hold', [{ kind: 'input_cancel_hold', input }]),
  ]
  const names = rulesOnTheIndicator(rules, { adapter: 0, short: 5, instance: 1 })
  assert.deepEqual(names, ['guests', 'evening'])
  assert.equal(bothLightIt(names), '«guests», «evening» in the rules light this indicator too: it shows whichever came last.')
  assert.equal(bothLightIt([]), null)
})

test('one brightness stands for every key only while the keys agree', () => {
  assert.equal(sameOnEvery([255, 255]), 255)
  assert.equal(sameOnEvery([255, 40]), null)
  assert.equal(sameOnEvery([]), null)
  assert.deepEqual([null, 0, 128, 255].map(brightnessText), ['not read', '0 %', '50 %', '100 %'])
})

test('a key has no LEDs only when the device was asked and has none', () => {
  const feedback = (probed: boolean, present: boolean) => ({ instances: [{ instance_number: 0, feedback: { probed, present } }] }) as never
  assert.equal(hasNoLeds(feedback(false, false), 0), false)
  assert.equal(hasNoLeds(feedback(true, true), 0), false)
  assert.equal(hasNoLeds(feedback(true, false), 0), true)
})
