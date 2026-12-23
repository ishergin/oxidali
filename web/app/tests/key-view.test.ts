import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonDeed, KeyAction, KeyRow } from '../src/api/types.js'
import {
  type KeyNames,
  actionText,
  aloneSummary,
  deedOf,
  deedTargets,
  deedText,
  keyCells,
  simpleOf,
  targetsText,
} from '../src/screens/key-view.js'

const names: KeyNames = {
  lamps: new Map([[1, 'floor lamp']]),
  shorts: new Map([[20, 'floor lamp']]),
  groups: new Map([[3, 'kitchen']]),
  scenes: new Map([[4, 'evening']]),
  channels: new Map([[2, 'hall']]),
}

const row = (part: Partial<KeyRow>): KeyRow => ({
  instance: 0,
  gesture: 'short_press',
  action: { kind: 'all_off' },
  events_ready: true,
  without_controller: { same: true, simpler: false, action: null },
  rules: [],
  ...part,
})

const instances = (types: number[]) => types.map((instance_type, instance_number) => ({ instance_type, instance_number }))
const titles = (types: number[], mode: Parameters<typeof keyCells>[1]) => keyCells(instances(types), mode, []).map((cell) => cell.title)

test('the keys are named as they stand on the wall, a third-party button by its instance', () => {
  assert.deepEqual(titles([1, 1, 1, 1], 'four_keys'), ['K1', 'K2', 'K3', 'K4'])
  assert.deepEqual(titles([2, 1, 1], 'encoder_and_two_keys'), ['K3', 'K4'])
  assert.deepEqual(titles([2, 1, 1], 'encoder_with_push_and_key'), ['Push', 'K4'])
  assert.deepEqual(titles([3, 1, 1], undefined), ['Button 1', 'Button 2'])
})

test('a gesture outside the usual three has a line only where something is set', () => {
  const [first, second] = keyCells(instances([1, 1]), 'four_keys', [{ instance: 1, gesture: 'long_press_stop' }])
  assert.deepEqual(first.gestures.map(([gesture]) => gesture), ['short_press', 'double_press', 'long_press_start'])
  assert.deepEqual(second.gestures.at(-1)?.slice(0, 2), ['long_press_stop', 'end of a hold'])
})

test('a line says what happens and to which lamps', () => {
  const lamp = { scope: 'virtual_lamp', adapter_id: 0, id: 1 } as const
  const group = { scope: 'group', adapter_id: 0, id: 3 } as const
  const said = (action: KeyAction) => [actionText(action, names), ...targetsText(action, names)]
  assert.deepEqual(said({ kind: 'toggle', targets: [lamp, group], level: null }), ['On / off', 'floor lamp', 'kitchen'])
  assert.deepEqual(said({ kind: 'on', targets: [group], level: 127 }), ['On at 50 %', 'kitchen'])
  assert.deepEqual(said({ kind: 'scene', targets: [group], scene: 4 }), ['Scene «evening»', 'kitchen'])
  assert.deepEqual(said({ kind: 'on_then_off', targets: [lamp], level: null, seconds: 120 }), ['On for 2 min', 'floor lamp'])
  assert.deepEqual(said({ kind: 'all_off' }), ['All off, leaving home', 'all lamps'])
  const steps = [{ command: 'off', target: group }, { command: 'pause', pause_ms: 5 }, { command: 'max', target: group }]
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: steps, dark: [], repeats: false }
  assert.deepEqual(said(list), ['3 commands', 'kitchen'])
})

const group3 = { scope: 'group', address: 3 } as const
const toggle: ButtonDeed = {
  repeats: false,
  condition: { kind: 'lamp', target: group3 },
  lit: [{ command: 'off', target: group3 }],
  dark: [{ command: 'last_active', target: group3 }],
}

test('what the button does alone is read back into the form it was written from', () => {
  const targets = [group3, { scope: 'short', address: 20 } as const]
  for (const kind of ['toggle', 'on', 'off', 'scene', 'dim'] as const) {
    const ask = kind === 'toggle' || kind === 'dim' ? group3 : null
    const simple = { kind, targets, ask, level: kind === 'on' ? 90 : null, scene: kind === 'scene' ? 4 : 0 }
    assert.deepEqual(simpleOf(deedOf(simple)), simple)
  }
  assert.equal(deedText(toggle, names), 'On / off')
  assert.deepEqual(deedTargets(toggle, names), ['kitchen'])
  assert.equal(deedText(null, names), 'Nothing')
})

test('a list the form has no word for stays a list', () => {
  const uneven = { ...toggle, dark: [...toggle.dark, { command: 'max', target: group3 }] }
  assert.equal(simpleOf(uneven), null)
  assert.equal(deedText(uneven, names), '3 commands')
  assert.equal(simpleOf({ ...toggle, repeats: true }), null)
})

test('the screen counts the keys that go dead or simpler before the controller is gone', () => {
  const works = row({ without_controller: { same: true, simpler: false, action: toggle } })
  const simpler = row({ without_controller: { same: true, simpler: true, action: toggle } })
  assert.deepEqual(aloneSummary([]), { text: 'No key has an action yet.', warns: false })
  assert.deepEqual(aloneSummary([works]), { text: 'Without the controller every key works the same.', warns: false })
  assert.deepEqual(aloneSummary([works, row({}), simpler, simpler]), {
    text: 'Without the controller 1 action does nothing, 2 actions do something simpler.',
    warns: true,
  })
  const ruleOnly = row({ action: null, rules: ['guests'] })
  assert.match(aloneSummary([ruleOnly]).text, /1 action does nothing/)
})
