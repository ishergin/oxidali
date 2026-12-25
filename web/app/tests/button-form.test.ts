import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonRecord, RuleJson } from '../src/api/types.js'
import {
  asksForAMode,
  bodyOf,
  changedOnTheButton,
  editButton,
  heldSettings,
  knobParts,
  overTheNewSettings,
  owesEvents,
  pendingDraft,
  portChangeCost,
  recordText,
  rulesOnKeys,
  unsavedButtonLine,
} from '../src/screens/button-form.js'

const RECORD: ButtonRecord = {
  port_mode: 'four_keys',
  indicators_fitted: true,
  controllers_group: 31,
  encoder_reversed: false,
  transitions_per_detent: 4,
  actions: [
    { instance: 0, gesture: 'short_press', repeats: false, condition: { kind: 'always' }, lit: [{ command: 'pause', pause_ms: 100 }], dark: [] },
  ],
}
const HELD = { generation: 7, settings: RECORD }

function edited(change: Parameters<typeof editButton>[2]) {
  const draft = editButton(HELD, null, change)
  assert.ok(draft)
  return draft
}

test('settings nobody has read hold nothing to edit', () => {
  assert.equal(heldSettings(null), null)
  assert.equal(heldSettings({ generation: null, read_at_ms: null, settings: null, mode: null }), null)
  assert.deepEqual(heldSettings({ generation: 7, read_at_ms: 1, mode: 'spare', settings: RECORD }), HELD)
})

test('a knob where keys were names the parts of the board it needs, and nothing else does', () => {
  const knob = { ...RECORD, port_mode: 'encoder_and_two_keys' as const }
  const pushed = { ...RECORD, port_mode: 'encoder_with_push_and_key' as const }
  assert.match(knobParts(RECORD, knob) ?? '', /10 nF at C26 and C27/)
  assert.match(knobParts(RECORD, pushed) ?? '', /10 nF at C26 and C27/)
  assert.equal(knobParts(knob, pushed), null, 'the board already has a knob')
  assert.equal(knobParts(knob, RECORD), null)
  assert.equal(knobParts(RECORD, { ...RECORD, indicators_fitted: false }), null)
})

test('other wiring asks a button that acts itself what it does without commands, and nothing else asks', () => {
  const alone = { generation: 7, read_at_ms: 1, mode: 'autonomous' as const, settings: { ...RECORD, controllers_group: null } }
  const knob = edited({ port_mode: 'encoder_and_two_keys' })
  assert.equal(asksForAMode(alone, knob), true)
  assert.equal(asksForAMode(alone, edited({ indicators_fitted: false })), false)
  assert.equal(asksForAMode({ ...alone, mode: null }, knob), true, 'nobody read whether it acts')
  assert.equal(asksForAMode({ ...alone, mode: null, settings: RECORD }, knob), false)
  assert.equal(asksForAMode({ ...alone, mode: null, settings: { ...alone.settings, actions: [] } }, knob), false)
  for (const mode of ['spare', 'events_only'] as const) assert.equal(asksForAMode({ ...alone, mode }, knob), false)
  assert.equal(bodyOf(HELD, knob, 'events_only').mode, 'events_only')
  assert.equal('mode' in bodyOf(HELD, knob), false)
})

test('an edit put back is no edit', () => {
  const draft = edited({ indicators_fitted: false })
  assert.deepEqual(draft, { generation: 7, edits: { indicators_fitted: false } })
  assert.equal(editButton(HELD, draft, { indicators_fitted: true }), null)
})

test('a save carries the whole record over the generation the operator saw', () => {
  assert.deepEqual(bodyOf(HELD, edited({ indicators_fitted: false })), {
    base_generation: 7,
    settings: { ...RECORD, indicators_fitted: false },
  })
})

test('another port mode takes the actions of the old keys away', () => {
  const body = bodyOf(HELD, edited({ port_mode: 'encoder_and_two_keys' }))
  assert.deepEqual(body.settings, { ...RECORD, port_mode: 'encoder_and_two_keys', actions: [] })
})

test('settings changed on the button meanwhile are told before a save, and my edits go over them', () => {
  const draft = edited({ indicators_fitted: false })
  const theirs = { generation: 8, settings: { ...RECORD, port_mode: 'encoder_and_two_keys' as const, actions: [] } }
  assert.equal(changedOnTheButton(HELD, draft), false)
  assert.equal(changedOnTheButton(theirs, draft), true)
  assert.equal(changedOnTheButton(theirs, null), false)
  const mine = overTheNewSettings(theirs, draft)
  assert.equal(changedOnTheButton(theirs, mine), false)
  assert.deepEqual(bodyOf(theirs, mine), { base_generation: 8, settings: { ...theirs.settings, indicators_fitted: false } })
})

test('edits the button already has are nothing to save', () => {
  const draft = edited({ indicators_fitted: false })
  const saved = { generation: 8, settings: { ...RECORD, indicators_fitted: false } }
  assert.equal(pendingDraft(saved, draft), null)
  assert.deepEqual(pendingDraft(HELD, draft), draft)
  assert.equal(pendingDraft(HELD, null), null)
})

test('events are offered only after a cut save, while a key still lacks them', () => {
  const keys = (...confirmed: boolean[]) => confirmed.map((event_scheme_confirmed) => ({ event_scheme_confirmed }))
  assert.equal(owesEvents(true, keys(true, false)), true)
  assert.equal(owesEvents(true, keys(true, true)), false)
  assert.equal(owesEvents(false, keys(false, false)), false)
})

test('a version is told in words', () => {
  assert.equal(recordText(RECORD), '4 keys, LEDs on, 1 key action')
  const knob = { ...RECORD, port_mode: 'encoder_with_push_and_key' as const, encoder_reversed: true, indicators_fitted: false, actions: [] }
  assert.equal(recordText(knob), 'Knob with push + key, turning right: less, LEDs off, no key actions')
  assert.equal(unsavedButtonLine(edited({ port_mode: 'encoder_and_two_keys' })), '1 unsaved change · Connected')
})

function rule(name: string, trigger: object, enabled = true): RuleJson {
  const runtime = { fire_count: 0, last_fired_at_ms: null, last_latency_ms: null, last_outcome: null, last_error: null }
  return { name, enabled, cooldown_ms: 0, hold_hcl: false, triggers: [trigger], conditions: [], actions: [], runtime }
}

test('a port change names the rules that start from a key of this button', () => {
  const key = { kind: 'input_event', adapter_id: 0, device_short_address: 5, instance_number: 0 }
  const rules = [
    rule('guests', key),
    rule('off already', key, false),
    rule('another button', { ...key, device_short_address: 6 }),
    rule('another adapter', { ...key, adapter_id: 1 }),
    rule('the button came back', { kind: 'input_device_power_cycled', adapter_id: 0, device_short_address: 5 }),
    rule('a cluster input', { ...key, kind: 'cluster_input_event' }),
  ]
  assert.deepEqual(rulesOnKeys(rules, 0, 5), ['guests'])
})

test('the cost of a port change is told with the rules it switches off', () => {
  assert.match(portChangeCost(['a']), /Rule «a» would .* it is switched off until you look at it\.$/)
  assert.match(portChangeCost(['a', 'b']), /Rules «a», «b» would .* they are switched off/)
  assert.doesNotMatch(portChangeCost([]), /[Rr]ule/)
  assert.match(portChangeCost(null), /Rules of its keys/)
})
