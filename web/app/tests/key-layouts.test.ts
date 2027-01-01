import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyRow, KeyTarget, Room } from '../src/api/types.js'
import { LAYOUTS, otherButtons, overlaid, planOf, roomSpots, sameKeys, twoScenes } from '../src/screens/key-layouts.js'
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
  assert.deepEqual(held(0), { kind: 'commands', depends_on: group(1), lit: [{ command: 'up', target: group(1) }], dark: [{ command: 'on_and_step_up', target: group(1) }], repeats: true })
  assert.deepEqual(held(2), { kind: 'commands', depends_on: null, lit: [{ command: 'down', target: group(1) }], dark: [], repeats: true })
  const alone = (instance: number) => plan.find((row) => row.instance === instance && row.gesture === 'long_press_start')?.without_controller.action
  const place = { scope: 'group', address: 1 }
  assert.deepEqual(alone(0), { repeats: true, condition: { kind: 'lamp', target: place }, lit: [{ command: 'up', target: place }], dark: [{ command: 'on_and_step_up', target: place }] })
  assert.deepEqual(alone(2), { repeats: true, condition: { kind: 'always' }, lit: [{ command: 'down', target: place }], dark: [] })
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

const lamp = (id: number): KeyTarget => ({ scope: 'virtual_lamp', adapter_id: 0, id })
const roomOf = (id: number, name: string, rows: [KeyTarget, number | null][]) =>
  ({ id, name, rows: rows.map(([target, usual]) => ({ target, usual, night: null, pause_ms: null, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false })) }) as unknown as Room
const bedroom = roomOf(1, 'bedroom', [[lamp(1), 200], [{ scope: 'cluster_channel', id: 2 }, 80], [lamp(3), null]])
const cellar = roomOf(2, 'cellar', [[lamp(4), null]])

test('a layout is offered for the rooms that light up', () => {
  assert.deepEqual(roomSpots([bedroom, cellar]), [{ name: 'bedroom', spot: { scope: 'room', id: 1, lights: [lamp(1), { scope: 'cluster_channel', id: 2 }] } }])
})

test('a layout made for a room asks for the room, and its scenes go to the lights of it', () => {
  const [{ spot }] = roomSpots([bedroom])
  const plan = planOf('one_room', [spot], spot, EVERYTHING, [2, 7])
  const said = plan.map(({ instance, gesture, room, action }) => [instance, gesture, room?.verb ?? action?.kind])
  assert.deepEqual(said, [
    [0, 'short_press', 'toggle'], [0, 'long_press_start', 'dim'], [1, 'short_press', 'scene'], [2, 'short_press', 'scene'],
    [3, 'short_press', 'off'], [3, 'long_press_start', 'off'],
  ])
  assert.deepEqual(plan[0].room, { room_id: 1, verb: 'toggle' })
  assert.deepEqual(plan[2].action, { kind: 'scene', targets: [lamp(1)], scene: 2 })
  assert.deepEqual([plan[5].room, plan[5].action], [null, { kind: 'off', targets: [EVERYTHING] }], 'the whole house is no room')
  assert.deepEqual(plan.map((row) => row.follows === true), [true, true, true, true, true, false])
})

test('a room dims up and down as a room, and its scenes go to its lights without the channels', () => {
  const spot = { scope: 'room' as const, id: 1, lights: Array.from({ length: 12 }, (_, id) => lamp(id)) }
  const held = planOf('up_and_down', [spot], spot, EVERYTHING, [0, 1]).filter((row) => row.gesture === 'long_press_start')
  assert.deepEqual(held.map(({ instance, room }) => [instance, room]), [[0, { room_id: 1, verb: 'dim_up' }], [2, { room_id: 1, verb: 'dim_down' }]])
  const channels = { ...spot, lights: [{ scope: 'cluster_channel' as const, id: 2 }] }
  assert.equal(planOf('one_room', [channels], channels, EVERYTHING, [0, 1]).some((row) => row.action?.kind === 'scene'), false)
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
  room: null,
  master: null,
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
