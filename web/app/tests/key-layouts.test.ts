import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyRow, KeyTarget } from '../src/api/types.js'
import { LAYOUTS, otherButtons, overlaid, planOf, sameKeys, twoScenes } from '../src/screens/key-layouts.js'
import { draftOf, problemOf, saveBody } from '../src/screens/key-form.js'

const group = (id: number): KeyTarget => ({ scope: 'group', adapter_id: 0, id })
const EVERYTHING: KeyTarget = { scope: 'broadcast', adapter_id: 0 }
const rooms = [group(1), group(3), group(4), group(5), group(6)]
const shape = (rows: readonly KeyRow[]) => rows.map((row) => `${row.instance} ${row.gesture} ${row.action?.kind}`)

test('one room gets a switch with dimming, two scenes and everything off', () => {
  const plan = planOf('one_room', rooms, group(3), EVERYTHING, [2, 7])
  assert.deepEqual(shape(plan), [
    '0 short_press toggle', '0 long_press_start dim', '1 short_press scene', '2 short_press scene',
    '3 short_press off', '3 long_press_start off',
  ])
  assert.deepEqual(plan[2].action, { kind: 'scene', targets: [group(3)], scene: 2 })
  assert.deepEqual(plan[3].action, { kind: 'scene', targets: [group(3)], scene: 7 })
  assert.deepEqual(plan[4].action, { kind: 'off', targets: [group(3)] })
  assert.deepEqual(plan[5].action, { kind: 'off', targets: [EVERYTHING] })
})

test('four rooms start from the chosen one and go round, each room once', () => {
  const targets = (list: readonly KeyTarget[], room: KeyTarget) =>
    planOf('four_rooms', list, room, EVERYTHING, [0, 1])
      .filter((row) => row.gesture === 'short_press')
      .map((row) => row.action && 'targets' in row.action && row.action.targets[0])
  assert.deepEqual(targets(rooms, group(5)), [group(5), group(6), group(1), group(3)])
  assert.deepEqual(targets(rooms.slice(0, 2), group(3)), [group(3), group(1)])
})

test('up and down brightens on the upper left key and darkens on the lower left one', () => {
  const plan = planOf('up_and_down', rooms, group(1), EVERYTHING, [0, 1])
  const held = (instance: number) => plan.find((row) => row.instance === instance && row.gesture === 'long_press_start')?.action
  assert.deepEqual(held(0), { kind: 'commands', depends_on: null, lit: [{ command: 'on_and_step_up', target: group(1) }], dark: [], repeats: true })
  assert.deepEqual(held(2), { kind: 'commands', depends_on: null, lit: [{ command: 'step_down', target: group(1) }], dark: [], repeats: true })
  assert.deepEqual(plan[plan.length - 1].action, { kind: 'off', targets: [EVERYTHING] })
})

test('every key of every layout can be saved as it is, and the button repeats it without the controller', () => {
  for (const [layout] of LAYOUTS)
    for (const room of [group(1), EVERYTHING])
      for (const row of planOf(layout, [room], room, EVERYTHING, [0, 1])) {
        assert.equal(problemOf(row.action), null, `${layout} ${row.instance} ${row.gesture}`)
        assert.notEqual(row.without_controller.action, null, `${layout} ${row.instance} ${row.gesture}`)
        assert.deepEqual(saveBody(draftOf(row), true), { action: row.action, without_controller: { same: true } })
      }
})

test('scenes with a name go first', () => {
  assert.deepEqual(twoScenes(new Map([[0, ''], [4, 'film'], [9, 'evening'], [11, 'x']])), [4, 9])
  assert.deepEqual(twoScenes(new Map([[1, 'film']])), [1, 0])
  assert.deepEqual(twoScenes(new Map()), [0, 1])
})

const toggle: KeyRow = {
  instance: 0,
  gesture: 'short_press',
  action: { kind: 'toggle', targets: [group(1)], level: null },
  events_ready: false,
  without_controller: { same: false, simpler: false, outdated: false, unknown_lamp: false, action: null },
  rules: ['guests'],
}

test('the same keys carry the actions and what the button does itself, and no rule', () => {
  const ruled: KeyRow = { ...toggle, instance: 1, action: null, without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: null } }
  const [copied, ...rest] = sameKeys([toggle, ruled])
  assert.deepEqual(rest, [], 'a key with nothing but a rule has nothing to copy')
  assert.deepEqual(copied.rules, [])
  assert.deepEqual(saveBody(draftOf(copied), true), { action: toggle.action, without_controller: { same: false, action: null } })
})

test('a proposed key covers the held one and leaves the others', () => {
  const plan = sameKeys([toggle])
  const other = { ...toggle, gesture: 'double_press' }
  assert.deepEqual(overlaid([{ ...toggle, rules: ['old'] }, other], plan), [other, ...plan])
})

test('another DB4B button is never the same one nor an ordinary panel', () => {
  const rows = [
    { short_address: 0, product: null },
    { short_address: 5, product: 'db4b' as const },
    { short_address: 6, product: 'db4b' as const },
  ]
  assert.deepEqual(otherButtons(rows, 5), [rows[2]])
})
