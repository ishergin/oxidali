import assert from 'node:assert/strict'
import test from 'node:test'

import type { MasterOff, MasterOn, MasterRow, MasterSwitch, MasterTarget, Room, RoomRowRead, RoomTarget } from '../src/api/types.js'
import type { KeyNames } from '../src/screens/key-view.js'
import {
  BLANK,
  type MasterDraft,
  isInARoom,
  isMasterLit,
  laneSays,
  isSameMaster,
  lastsSays,
  masterBody,
  masterDoors,
  masterRefusal,
  movedPlace,
  offChoices,
  offOf,
  onChoices,
  onOf,
  pauseSays,
  placeBadge,
  placeHref,
  placeName,
  placesToOffer,
  rowSays,
  runOn,
  runOut,
  spanOf,
  stateSays,
  stepsOf,
  ticksOf,
  turnsNow,
  withPlace,
  withPlaceChange,
  withoutPlace,
} from '../src/screens/masters-view.js'
import { ALONE, UNSENSED } from './room-fixtures.js'

const names: KeyNames = {
  lamps: new Map([[1, 'Floor lamp'], [2, 'Porch']]),
  shorts: new Map(),
  groups: new Map([[3, 'Kitchen spots']]),
  scenes: new Map(),
  channels: new Map([[2, 'Terrace']]),
  rooms: new Map([[1, 'Hall'], [2, 'Bedroom'], [3, 'Kitchen']]),
  masters: new Map([[1, 'Ground floor'], [2, 'Whole house']]),
}
const HALL = { scope: 'room' as const, id: 1 }
const BEDROOM = { scope: 'room' as const, id: 2 }
const KITCHEN = { scope: 'room' as const, id: 3 }
const FLOOR = { scope: 'master_switch' as const, id: 1 }
const lamp = (id: number): RoomTarget => ({ scope: 'virtual_lamp', adapter_id: 0, id })
const spots: RoomTarget = { scope: 'group', adapter_id: 0, id: 3 }
const OFF: MasterOff = { kind: 'off' }
const TABLE: MasterOn = { kind: 'by_the_table' }

const row = (target: MasterTarget, more: Partial<MasterRow> = {}): MasterRow => ({ target, off: OFF, on: TABLE, pause_ms: null, missing: false, ...more })
const master = (id: number, name: string, rows: MasterRow[], more: Partial<MasterSwitch> = {}): MasterSwitch => ({ id, revision: id, name, pause_ms: 1000, night: 'nowhere', rows, part_of: [], keys: [], ...more })
const light = (target: RoomTarget, usual: number | null = 200, night: number | null = null): RoomRowRead => ({ target, usual, night, pause_ms: null, nightlight: false, ...ALONE, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false })
const room = (id: number, name: string, rows: RoomRowRead[]): Room => ({ id, revision: id, name, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, rows, keys: [] })

const ROOMS = [room(1, 'Hall', [light(lamp(1), 200, 10)]), room(2, 'Bedroom', [light(lamp(4))]), room(3, 'Kitchen', [light(spots)])]
const GROUND = master(1, 'Ground floor', [row(KITCHEN), row(HALL, { pause_ms: 300 })], { part_of: [2] })
const HOUSE = master(2, 'Whole house', [row(FLOOR), row(BEDROOM), row(lamp(2))], { pause_ms: 2000 })
const MASTERS = [GROUND, HOUSE]

test('a place is called by its name and led to by its page', () => {
  assert.deepEqual([FLOOR, HALL, lamp(1)].map((target) => placeName(target, names)), ['Ground floor', 'Hall', 'Floor lamp'])
  assert.equal(placeName({ scope: 'master_switch', id: 7 }, names), 'master switch 7')
  assert.deepEqual([FLOOR, HALL, lamp(1)].map(placeHref), ['#/master-switches/1', '#/rooms/1', null])
  assert.equal(placeBadge(FLOOR), 'master switch')
  assert.match(placeBadge(spots), / 3$/)
})

test('a new row goes out and comes on by the table, and the first list of lists takes the night of the house', () => {
  const one = withPlace(BLANK, HALL, true)
  assert.deepEqual([one.night, one.rows], ['nowhere', [row(HALL)]])
  const two = withPlace(one, FLOOR, true)
  assert.equal(two.night, 'whole_house')
  assert.equal(withPlace({ ...two, night: 'nowhere' }, { scope: 'master_switch', id: 3 }, true).night, 'nowhere', 'what was chosen by hand stays')
  assert.equal(withPlace({ ...one, night: 'its_rooms' }, FLOOR, true).night, 'its_rooms')
  assert.equal(withPlace(one, FLOOR, false).night, 'nowhere', 'a list that is there already keeps its night')
})

test('rows move, change and leave without touching the others', () => {
  const draft: MasterDraft = { ...BLANK, rows: [row(HALL), row(BEDROOM), row(KITCHEN)] }
  const order = ({ rows }: MasterDraft) => rows.map(({ target }) => target.id)
  assert.deepEqual([order(movedPlace(draft, 0, 1)), order(movedPlace(draft, 2, -1)), order(withoutPlace(draft, 1))], [[2, 1, 3], [1, 3, 2], [1, 3]])
  assert.deepEqual(withPlaceChange(draft, 1, { pause_ms: 0 }).rows.map(({ pause_ms }) => pause_ms), [null, 0, null])
  assert.deepEqual(order(draft), [1, 2, 3], 'the draft itself stays')
})

test('what is sent has a trimmed name, no read-only field and the revision only where there is one', () => {
  const draft: MasterDraft = { name: ' Night ', pause_ms: 100, night: 'its_rooms', rows: [row(HALL, { missing: true })] }
  assert.deepEqual(masterBody(draft), { name: 'Night', pause_ms: 100, night: 'its_rooms', rows: [{ target: HALL, off: OFF, on: TABLE, pause_ms: null }] })
  assert.equal(masterBody(draft, 0).revision, 0)
  assert.equal(isSameMaster(GROUND, { ...GROUND, name: 'Ground floor ' }), true)
  assert.equal(isSameMaster(GROUND, { ...GROUND, pause_ms: 0 }), false)
})

test('a room has a night light to go out by, a light has a level to come on at, a list has neither', () => {
  const kinds = (choices: readonly (readonly [string, string])[]) => choices.map(([kind]) => kind)
  assert.deepEqual([HALL, lamp(1), FLOOR].map((target) => kinds(offChoices(target, names))), [['off', 'night_light_first', 'leave_alone'], ['off', 'leave_alone'], ['off', 'leave_alone']])
  assert.deepEqual([HALL, lamp(1), FLOOR].map((target) => kinds(onChoices(target, names, true))), [
    ['by_the_table', 'as_it_was', 'leave_alone'],
    ['by_the_table', 'as_it_was', 'at_level', 'leave_alone'],
    ['by_the_table', 'leave_alone'],
  ])
  assert.deepEqual([offChoices(FLOOR, names)[0][1], onChoices(FLOOR, names, false)[0][1]], ['As in Ground floor', 'As in Ground floor'])
  assert.deepEqual([true, false].map((stands) => onChoices(lamp(1), names, stands)[0][1]), ['On, from the table', 'On, at its last level'])
})

test('a choice taken again keeps its number, a new one starts with the usual', () => {
  const held: MasterOff = { kind: 'night_light_first', seconds: 45 }
  assert.deepEqual([offOf('night_light_first', held), offOf('night_light_first', OFF), offOf('off', held)], [held, { kind: 'night_light_first', seconds: 20 }, OFF])
  const level: MasterOn = { kind: 'at_level', level: 9 }
  assert.deepEqual(onOf('at_level', level), level)
  assert.equal(onOf('at_level', TABLE).kind, 'at_level')
  assert.deepEqual(onOf('as_it_was', level), { kind: 'as_it_was' })
})

test('a light stands in a room by its own row, by a group row and as the group of a lamp', () => {
  const members = new Map([[3, [7, 8]], [4, [1]]])
  const stands = (target: MasterTarget) => isInARoom(target, ROOMS, members)
  assert.deepEqual([stands(lamp(1)), stands(lamp(7)), stands(spots), stands(HALL)], [true, true, true, true])
  assert.equal(stands({ scope: 'group', adapter_id: 0, id: 4 }), true, 'its only lamp stands in the hall')
  assert.deepEqual([stands(lamp(2)), stands({ scope: 'cluster_channel', id: 1 }), stands(FLOOR)], [false, false, false])
})

test('a row says only what is not usual about going out, and always how it comes on', () => {
  assert.equal(rowSays(row(HALL), false), 'on from the table')
  assert.equal(rowSays(row(lamp(2)), false), 'on at its last level')
  assert.equal(rowSays(row(lamp(1)), true), 'on from the table')
  assert.equal(rowSays(row(HALL, { off: { kind: 'night_light_first', seconds: 20 }, on: { kind: 'as_it_was' } }), false), 'night light for 20 s, then off, on as it was')
  assert.equal(rowSays(row(lamp(1), { on: { kind: 'at_level', level: 254 } }), true), 'on at 100 %')
  assert.equal(rowSays(row(HALL, { on: { kind: 'leave_alone' } }), false), 'not switched on')
  assert.equal(rowSays(row(HALL, { off: { kind: 'leave_alone' } }), false), 'not switched off, on from the table')
  assert.equal(rowSays(row(HALL, { off: { kind: 'leave_alone' }, on: { kind: 'leave_alone' } }), false), 'left alone')
  assert.equal(rowSays(row(FLOOR), false), 'as in its own list')
  assert.deepEqual([pauseSays(0), pauseSays(1500), pauseSays(20000)], ['', '1.5 s', '20 s'])
})

test('a list inside another one gives its rows, and after the last of them comes the pause of the outer row', () => {
  const steps = stepsOf(HOUSE, MASTERS)
  assert.deepEqual(steps.map(({ target, pause_ms, part }) => [placeName(target, names), pause_ms, part]), [
    ['Kitchen', 1000, 1],
    ['Hall', 2000, 1],
    ['Bedroom', 2000, null],
    ['Porch', 2000, null],
  ])
  const quiet = stepsOf({ ...HOUSE, rows: [row(FLOOR, { on: { kind: 'leave_alone' }, pause_ms: 0 })] }, MASTERS)
  assert.deepEqual(quiet.map(({ off, on, pause_ms }) => [off.kind, on.kind, pause_ms]), [['off', 'leave_alone', 1000], ['off', 'leave_alone', 0]])
  const kept = stepsOf({ ...HOUSE, rows: [row(FLOOR, { off: { kind: 'leave_alone' } })] }, MASTERS)
  assert.deepEqual(kept.map(({ off, on }) => [off.kind, on.kind]), [['leave_alone', 'by_the_table'], ['leave_alone', 'by_the_table']])
  assert.deepEqual(stepsOf({ ...HOUSE, rows: [row({ scope: 'master_switch', id: 9 })] }, MASTERS), [], 'a deleted list gives none')
})

const barsOf = ({ lanes }: ReturnType<typeof runOut>) => lanes.map(({ bars }) => bars.map(({ from_ms, to_ms }) => [from_ms, to_ms]))

test('going out, every row waits for the pauses above it, and coming on for the same ones from below', () => {
  const steps = stepsOf({ ...BLANK, rows: [row(HALL), row(BEDROOM, { pause_ms: 500 }), row(KITCHEN)] }, [])
  const [out, on] = [runOut(steps, ROOMS), runOn(steps, ROOMS)]
  assert.deepEqual([out.lasts_ms, barsOf(out)], [1500, [[[0, 0]], [[0, 1000]], [[0, 1500]]]])
  assert.deepEqual([on.lasts_ms, barsOf(on)], [1500, [[[0, null]], [[500, null]], [[1500, null]]]])
  assert.deepEqual(on.lanes.map(({ step }) => placeName(step.target, names)), ['Kitchen', 'Bedroom', 'Hall'], 'the first to come on stands first')
})

test('a row that is left alone takes no time, and its pause is not waited for', () => {
  const steps = stepsOf({ ...BLANK, rows: [row(HALL), row(BEDROOM, { off: { kind: 'leave_alone' }, on: { kind: 'leave_alone' }, pause_ms: 9000 }), row(KITCHEN)] }, [])
  const [out, on] = [runOut(steps, ROOMS), runOn(steps, ROOMS)]
  assert.deepEqual([out.lasts_ms, on.lasts_ms], [1000, 1000])
  assert.deepEqual([out.lanes[1].says, on.lanes[1].says, on.lanes[1].bars], ['left alone', 'left alone', []])
  assert.deepEqual(out.lanes[1].bars, [{ from_ms: 0, to_ms: null, isNightLight: false }])
})

test('a night light burns from the turn of its room and holds nobody up', () => {
  const night: MasterOff = { kind: 'night_light_first', seconds: 20 }
  const steps = stepsOf({ ...BLANK, rows: [row(BEDROOM), row(HALL, { off: night }), row(KITCHEN)] }, [])
  const out = runOut(steps, ROOMS)
  assert.deepEqual(out.lanes[1].bars, [{ from_ms: 0, to_ms: 1000, isNightLight: false }, { from_ms: 1000, to_ms: 21000, isNightLight: true }])
  assert.deepEqual([out.lanes[2].bars[0].to_ms, out.lasts_ms], [2000, 21000])
  const without = runOut(stepsOf({ ...BLANK, rows: [row(BEDROOM, { off: night })] }, []), ROOMS)
  assert.equal(without.lanes[0].bars.length, 1, 'no light of the bedroom has a night level')
})

test('a room with nothing to switch says so and is passed by', () => {
  const rooms = [room(1, 'Hall', []), room(2, 'Bedroom', [light(lamp(4), null, 20)]), ROOMS[2]]
  const steps = stepsOf({ ...BLANK, rows: [row(KITCHEN), row(HALL), row(BEDROOM)] }, [])
  assert.deepEqual(runOut(steps, rooms).lanes.map(({ says }) => says), [null, 'no lights yet', null])
  const on = runOn(steps, rooms)
  assert.deepEqual([on.lanes.map(({ says }) => says), on.lasts_ms], [['nothing in it comes on', 'nothing in it comes on', null], 0])
})

test('a length is said in seconds and then in minutes, and the scale has a few round marks', () => {
  assert.deepEqual([0, 400, 59900, 60000, 125000].map(lastsSays), ['all at once', '0.4 s', '59.9 s', '1 min', '2 min 5 s'])
  assert.deepEqual(ticksOf(spanOf([{ lasts_ms: 0, lanes: [] }])), [0, 1000])
  assert.deepEqual(ticksOf(6500), [0, 1000, 2000, 3000, 4000, 5000, 6000])
  for (const seconds of [3, 21, 95, 400, 5000, 36000]) assert.ok(ticksOf(seconds * 1000).length <= 31, `${seconds}`)
  assert.equal(spanOf([{ lasts_ms: 10000, lanes: [] }, { lasts_ms: 2000, lanes: [] }]) > 10000, true)
})

test('a list is lit while a row it lights burns, and says when only some do', () => {
  const lamps = (rooms: Record<number, boolean | null>, one: boolean | null = false) => ({ isRead: true, isRoomLit: (id: number) => rooms[id] ?? null, isLit: () => one, rooms: ROOMS })
  const steps = stepsOf(HOUSE, MASTERS)
  const said = (now: ReturnType<typeof lamps>) => [stateSays(steps, now), isMasterLit(steps, now), turnsNow(steps, now)]
  assert.deepEqual(said(lamps({ 1: true, 2: true, 3: true }, true)), ['lit', true, 'off'])
  assert.deepEqual(said(lamps({ 1: false, 2: true, 3: false })), ['partly lit', true, 'off'])
  assert.deepEqual(said(lamps({ 1: false, 2: false, 3: false })), ['dark', false, 'on'])
  assert.deepEqual(said(lamps({ 1: false, 2: false })), ['dark', false, 'on'], 'one that is not heard is taken for a dark one')
  assert.deepEqual(said(lamps({}, null)), ['state not heard yet', null, 'on'])
  assert.deepEqual(said({ ...lamps({ 1: false, 2: false, 3: false }), isRead: false }), ['state not heard yet', null, 'on'], 'nothing is said before the lamps are read')
  assert.equal(stateSays([], lamps({})), 'nothing to switch')
  const bare = { ...lamps({ 1: true, 2: true, 3: false }, true), rooms: [ROOMS[0], ROOMS[1], room(3, 'Kitchen', [])] }
  assert.equal(stateSays(steps, bare), 'lit', 'a room without lights is not waited for')
  const half = stepsOf({ ...HOUSE, rows: [row(HALL, { on: { kind: 'leave_alone' } }), row(BEDROOM)] }, [])
  assert.equal(stateSays(half, lamps({ 1: true, 2: false })), 'dark', 'a row it never lights is not asked')
  const kept = stepsOf({ ...HOUSE, rows: [row(HALL, { off: { kind: 'leave_alone' } }), row(BEDROOM)] }, [])
  assert.deepEqual([isMasterLit(kept, lamps({ 1: true, 2: false })), turnsNow(kept, lamps({ 1: true, 2: false }))], [true, 'on'], 'what it cannot put out does not turn it to off')
  assert.equal(turnsNow(kept, lamps({ 1: true, 2: true })), 'off')
  const neverLit = stepsOf({ ...HOUSE, rows: [row(HALL, { off: { kind: 'leave_alone' } }), row(BEDROOM, { on: { kind: 'leave_alone' } })] }, [])
  assert.deepEqual([true, false, null].map((hall) => turnsNow(neverLit, lamps({ 1: hall, 2: true }))), ['off', 'on', 'on'], 'with nothing left to light, what can go out goes out')
  const onlyOff = stepsOf({ ...HOUSE, rows: [row(HALL, { on: { kind: 'leave_alone' } })] }, [])
  assert.deepEqual([stateSays(onlyOff, lamps({ 1: true })), turnsNow(onlyOff, lamps({ 1: false }))], ['lit', 'off'])
})

test('nightlights are not put out by a master switch, and their room takes no time', () => {
  const dim = { ...light(lamp(4), null, 20), nightlight: true }
  const steps = stepsOf({ ...BLANK, pause_ms: 5000, rows: [row(HALL), row(BEDROOM)] }, [])
  const only = [room(1, 'Hall', [dim]), ROOMS[1]]
  assert.deepEqual([runOut(steps, only).lanes.map(({ says }) => says), runOut(steps, only).lasts_ms], [['only nightlights, they stay on', null], 0])
  const beside = [room(1, 'Hall', [dim, light(lamp(1), 100, null)]), ROOMS[1]]
  assert.equal(runOut(steps, beside).lasts_ms, 5000)
  const lights = stepsOf({ ...BLANK, pause_ms: 5000, rows: [row(HALL, { off: { kind: 'night_light_first', seconds: 20 } }), row(BEDROOM)] }, [])
  assert.deepEqual(runOut(lights, only).lanes.map(laneSays), ['night light at once, off at 20 s', 'off at 5 s'])
  assert.deepEqual(runOn(lights, ROOMS).lanes.map(laneSays), ['on at once', 'on at 5 s'])
})

const LIGHTS = [
  { label: 'Lamps', options: [{ value: lamp(1), label: 'Floor lamp' }, { value: lamp(2), label: 'Porch' }] },
  { label: 'Groups', options: [{ value: spots, label: 'Kitchen spots' }] },
]
const offered = (draft: MasterDraft, id: number | null, masters: readonly MasterSwitch[] = MASTERS) =>
  Object.fromEntries(placesToOffer(draft, id, { masters, rooms: ROOMS, names, members: new Map([[spots.id, [2]]]) }, LIGHTS).map(({ label, options }) => [label, options.map((one) => [one.label, one.why])]))

test('what can be added is offered, and what cannot says why', () => {
  assert.deepEqual(offered({ ...BLANK, rows: [row(HALL)] }, null), {
    Rooms: [['Bedroom', null], ['Kitchen', null]],
    'Master switches': [['Ground floor', 'Hall is in the list'], ['Whole house', 'holds others itself']],
    Lamps: [['Floor lamp', 'Hall is in the list'], ['Porch', null]],
    Groups: [['Kitchen spots', null]],
  })
  assert.deepEqual(offered({ ...BLANK, rows: [row(FLOOR), row(lamp(2))] }, null), {
    Rooms: [['Hall', 'Ground floor is in the list'], ['Bedroom', null], ['Kitchen', 'Ground floor is in the list']],
    'Master switches': [['Whole house', 'holds others itself']],
    Lamps: [['Floor lamp', 'Ground floor is in the list']],
    Groups: [['Kitchen spots', 'Ground floor is in the list']],
  })
})

test('a room whose light is in the list by itself is not offered, and a held list takes no lists', () => {
  assert.deepEqual(offered({ ...BLANK, rows: [row(lamp(1))] }, null).Rooms, [['Hall', 'Floor lamp is in the list'], ['Bedroom', null], ['Kitchen', null]])
  assert.deepEqual(offered({ ...BLANK, rows: [row(spots)] }, null).Lamps, [['Floor lamp', null], ['Porch', 'Kitchen spots is in the list']], 'a lamp stands in the list with its group')
  assert.deepEqual(offered(GROUND, 1).Rooms, [['Bedroom', 'Bedroom is in Whole house']], 'a list inside another one takes nothing the other has')
  const cellar = master(3, 'Cellar', [])
  assert.deepEqual(offered(GROUND, 1, [...MASTERS, cellar])['Master switches'], [['Whole house', 'Whole house holds this one'], ['Cellar', 'Whole house holds this one']])
})

test('a refusal of the controller is said with the names of the places', () => {
  const draft: MasterDraft = { ...BLANK, rows: [row(HALL), row(FLOOR)] }
  const says = (body: object) => masterRefusal(body, draft, names)
  assert.equal(says({ message: 'master_light_twice', field: 'rows[1].target', light: lamp(1), master_id: null }), 'with Ground floor, Floor lamp would stand twice in this list. A light stands in a list once.')
  assert.equal(says({ message: 'master_light_twice', field: 'rows[0].target', light: lamp(1), master_id: 2 }), 'with Hall, Floor lamp would stand twice in Whole house, which holds this list. A light stands in a list once.')
  assert.equal(says({ message: 'master_is_a_part', field: 'rows[1].target', master_id: 2 }), 'Whole house holds this one, so it cannot hold Ground floor.')
  assert.equal(says({ message: 'master_holds_masters', field: 'rows[1].target' }), 'Ground floor holds other master switches itself, so it cannot stand in this one.')
  assert.equal(says({ message: 'master_is_held', master_id: 2 }), 'it stands in Whole house. Take it out of there first.')
  assert.equal(says({ message: 'master_row_unknown', field: 'rows[0].target' }), 'there is no Hall any more. Take it out of the list.')
  assert.equal(says({ message: 'masters_limit_reached', limit: 8 }), '8 master switches is all the controller keeps. Delete one first.')
  assert.equal(says({ message: 'master_rows_limit_reached', limit: 64 }), '64 rows in all master switches together is all the controller keeps.')
  assert.match(says({ message: 'master_stale_revision' }) ?? '', /changed on another screen/)
  assert.match(says({ message: 'master_name_taken' }) ?? '', /with this name/)
  assert.deepEqual([says({ message: 'invalid_value' }), masterRefusal(undefined, null, names)], [null, null])
})

test('a master switch is saved once it is changed, and never with a list just emptied', () => {
  const rows = [row(KITCHEN)]
  const page = { held: rows, edited: null, isLocked: false, problem: null }
  assert.deepEqual(masterDoors(page), { unsaved: false, closed: true })
  assert.deepEqual(masterDoors({ ...page, edited: rows }), { unsaved: true, closed: false })
  assert.deepEqual(masterDoors({ ...page, edited: [] }), { unsaved: true, closed: true })
  assert.deepEqual(masterDoors({ ...page, held: [], edited: [] }), { unsaved: true, closed: false }, 'its rooms were deleted, a new name is saved')
  assert.deepEqual(masterDoors({ ...page, edited: rows, problem: 'empty' }), { unsaved: true, closed: true })
  assert.deepEqual(masterDoors({ ...page, edited: rows, isLocked: true }), { unsaved: true, closed: true })
})

test('a new master switch can be cancelled from the start and added with its first row', () => {
  const page = { held: null, edited: null, isLocked: false, problem: null }
  assert.deepEqual(masterDoors(page), { unsaved: true, closed: true })
  assert.deepEqual(masterDoors({ ...page, edited: [] }), { unsaved: true, closed: true })
  assert.deepEqual(masterDoors({ ...page, edited: [row(KITCHEN)] }), { unsaved: true, closed: false })
})
