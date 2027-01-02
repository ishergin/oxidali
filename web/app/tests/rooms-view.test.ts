import assert from 'node:assert/strict'
import test from 'node:test'

import type { Room, RoomRowRead } from '../src/api/types.js'
import {
  NO_EDITS,
  bodyOf,
  moved,
  nameProblem,
  nothingAtNight,
  pauseOf,
  typedPause,
  pauseText,
  refusal,
  refusedBy,
  sentence,
  rowNotes,
  saveEach,
  stillToSave,
  standsIn,
  isTableEdited,
  roomDoors,
  rowKey,
  withChange,
  withEdit,
  withRow,
  withoutRow,
} from '../src/screens/rooms-view.js'
import { ALONE, UNSENSED } from './room-fixtures.js'

const lamp = (id: number) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id })
const group = (id: number) => ({ scope: 'group' as const, adapter_id: 0, id })
const channel = (id: number) => ({ scope: 'cluster_channel' as const, id })
const row = (target: RoomRowRead['target'], more: Partial<RoomRowRead> = {}): RoomRowRead => ({ target, usual: 200, night: null, pause_ms: null, nightlight: false, ...ALONE, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false, ...more })
const room = (id: number, name: string, rows: RoomRowRead[] = []): Room => ({ id, revision: id * 10, name, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, rows, keys: [] })

const names = {
  lamps: new Map([[1, 'Chandelier'], [2, 'Table']]),
  shorts: new Map<number, string>(),
  groups: new Map([[6, 'Window']]),
  scenes: new Map<number, string>(),
  channels: new Map([[2, 'Terrace']]),
  rooms: new Map<number, string>(),
  masters: new Map<number, string>(),
}

test('a pause is typed in seconds, with a point or a comma, and an empty one is the common one', () => {
  assert.deepEqual(['0,5', '0.5', ' 2 ', '0', '60', ''].map(pauseOf), [500, 500, 2000, 0, 60_000, null])
  assert.deepEqual(['60.1', '-1', 'soon'].map(pauseOf), [undefined, undefined, undefined])
  assert.deepEqual([null, 0, 500, 2000].map(pauseText), ['', '0', '0.5', '2'])
})

test('a room is sent whole, with the revision it was read at and without what is only read', () => {
  const key = { adapter_id: 0, short_address: 5, instance: 1, gesture: 'short_press' }
  const night = { begins: 'by_itself' as const, key: { ...key, missing: true }, hours: null, dark_minutes: 5, takes_along: [2] }
  const hall = { ...room(1, ' Hall ', [row(lamp(1), { nightlight: true, missing: true, elsewhere: [{ adapter_id: 0, id: 2, room_id: 3 }] })]), night }
  assert.deepEqual(bodyOf(hall, 10), {
    revision: 10,
    name: 'Hall',
    off_order: 'reversed',
    pause_ms: 0,
    night: { ...night, key },
    sensors: [],
    rows: [{ target: lamp(1), usual: 200, night: null, pause_ms: null, nightlight: true, ...ALONE }],
  })
})

test('an edit keeps the room it started from, and one that returns to it is no edit', () => {
  const hall = room(1, 'Hall', [row(lamp(1))])
  const once = withEdit(NO_EDITS, hall, withChange(hall, lamp(1), { usual: 100 }))
  const polled = { ...hall, revision: 99 }
  const twice = withEdit(once, polled, withChange(once.get(1)!.room, lamp(1), { night: 20 }))
  assert.equal(twice.get(1)!.base.revision, 10)
  assert.deepEqual(twice.get(1)!.room.rows.map(({ usual, night }) => [usual, night]), [[100, 20]])
  assert.equal(withEdit(twice, polled, hall).size, 0)
  assert.equal(withEdit(NO_EDITS, hall, { ...hall, name: `${hall.name} ` }).size, 1, 'a space typed at the end is not taken back')
})

test('rows are added at the end, moved by one and taken out', () => {
  const hall = withRow(room(1, 'Hall', [row(lamp(1)), row(group(6))]), { target: channel(2), usual: null, night: 80, pause_ms: null, nightlight: false, ...ALONE })
  const order = (one: Room) => one.rows.map(({ target }) => rowKey(target))
  assert.deepEqual(order(moved(hall, 2, -1)), [lamp(1), channel(2), group(6)].map(rowKey))
  assert.deepEqual(order(moved(hall, 0, 1)), [group(6), lamp(1), channel(2)].map(rowKey))
  assert.deepEqual(order(withoutRow(hall, group(6))), [lamp(1), channel(2)].map(rowKey))
  assert.equal(standsIn([hall]).get(rowKey(channel(2)))?.name, 'Hall')
  assert.equal(standsIn([hall]).get(rowKey(lamp(2))), undefined)
})

test('a name is checked before it is sent: empty, too long, or another room has it in any case', () => {
  const rooms = [room(1, 'Кухня')]
  assert.equal(nameProblem('  ', rooms, null), 'empty')
  assert.equal(nameProblem('я'.repeat(32), rooms, null), null)
  assert.equal(nameProblem('я'.repeat(33), rooms, null), 'long')
  assert.equal(nameProblem(' кухня ', rooms, null), 'taken')
  assert.equal(nameProblem('кухня', rooms, 1), null)
  const twins = [...rooms, room(2, 'кухня')]
  assert.equal(nameProblem('кухня', twins, 2), null)
  assert.equal(nameProblem('КУХНЯ', twins, 2), 'taken')
})

test('a row says that its lamp is gone, or which lamp of its group another room holds', () => {
  const rooms = [room(3, 'Kitchen')]
  assert.deepEqual(rowNotes(row(lamp(9), { missing: true }), rooms, names), ['no such lamp'])
  assert.deepEqual(rowNotes(row(group(6), { elsewhere: [{ adapter_id: 0, id: 2, room_id: 3 }] }), rooms, names), [
    'Table is in this group and stands in Kitchen: the row there counts',
  ])
  assert.deepEqual(rowNotes(row(lamp(1)), rooms, names), [])
})

test('a room without one light at night is told apart from a room without lights', () => {
  assert.equal(nothingAtNight(room(1, 'Hall', [row(lamp(1))])), true)
  assert.equal(nothingAtNight(room(1, 'Hall', [row(lamp(1)), row(lamp(2), { night: 20 })])), false)
  assert.equal(nothingAtNight(room(1, 'Hall')), false)
})

test('a refusal names the light and the room in the way', () => {
  const rooms = [room(3, 'Kitchen')]
  const hall = room(1, 'Hall', [row(lamp(1)), row(group(6))])
  const told = (body: object) => refusal(body, hall, rooms, names)
  assert.equal(told({ message: 'room_lamp_taken', field: 'rows[1].target', lamp: { adapter_id: 0, id: 2 }, room_id: 3 }), 'Window holds the lamp Table, and it stands in Kitchen. A lamp stands in one room.')
  assert.equal(told({ message: 'room_lamp_taken', field: 'rows[0].target', lamp: { adapter_id: 0, id: 1 }, room_id: 3 }), 'Chandelier stands in Kitchen. A lamp stands in one room.')
  assert.equal(told({ message: 'room_light_taken', field: 'rows[1].target', room_id: 3 }), 'Window stands in Kitchen. A light stands in one room.')
  assert.match(told({ message: 'room_stale_revision' })!, /another screen/)
  assert.equal(told({ message: 'room_cannot_take_along', room_id: 3 }), 'Kitchen begins the night by itself, so no room takes it along.')
  assert.equal(told({ message: 'room_is_taken_along', room_id: 3 }), 'Kitchen takes this room along, so its night does not begin by itself.')
  assert.equal(told({ message: 'room_cannot_take_along', room_id: 9 }), 'room 9 is not there any more. Take it out of “Takes along”.')
  assert.match(told({ message: 'night.hours.at_latest', field: 'night.hours.at_latest' })!, /hours of the night do not follow one another/)
  assert.match(refusal({ message: 'until_weekend', field: 'until_weekend' }, null, rooms, names)!, /hours of the night/)
  assert.equal(told({ message: 'night.dark_minutes', field: 'night.dark_minutes' }), null)
  assert.equal(refusal({ message: 'night_stale_revision' }, null, rooms, names), 'they were changed on another screen meanwhile.')
  assert.match(refusal({ message: 'rooms_limit_reached', limit: 32 }, null, rooms, names)!, /^32 rooms/)
  assert.match(told({ message: 'room_rows_limit_reached', limit: 128 })!, /^128 lights/)
  assert.equal(told({ message: 'room_name_taken' }), 'there is a room with this name.')
  assert.equal(told({ message: 'room_light_unknown', field: 'rows[1].target' }), 'the controller has no Window.')
  assert.equal(told({ message: 'something else' }), null)
  assert.equal(refusal(undefined, null, rooms, names), null)
  assert.match(refusedBy('store_failed')!, /flash/)
  assert.match(refusedBy('confirmation_timeout')!, /may have done it/)
  assert.match(refusedBy('execution_failed')!, /nothing was written/)
  assert.match(refusedBy('not_found')!, /deleted on another screen/)
  assert.equal(refusedBy('bad_gateway'), null)
  assert.equal(sentence('it was changed.'), 'It was changed.')
})

const edited = (...ids: number[]) =>
  ids.reduce((edits, id) => {
    const held = room(id, `Room ${id}`, [row(lamp(id))])
    return withEdit(edits, held, withChange(held, lamp(id), { usual: 100 }))
  }, NO_EDITS)

test('a room can be discarded and saved only once it is changed, and not saved under a wrong name', () => {
  assert.deepEqual(roomDoors(NO_EDITS, 1, false, null), { unsaved: false, closed: true })
  assert.deepEqual(roomDoors(edited(2), 1, false, null), { unsaved: false, closed: true })
  assert.deepEqual(roomDoors(edited(1), 1, false, null), { unsaved: true, closed: false })
  assert.deepEqual(roomDoors(edited(1), 1, false, 'taken'), { unsaved: true, closed: true })
  assert.deepEqual(roomDoors(edited(1), 1, true, null), { unsaved: true, closed: true })
})

test('the table is changed by a room and by the hours of the night', () => {
  assert.equal(isTableEdited(NO_EDITS, null), false)
  assert.equal(isTableEdited(edited(1), null), true)
  assert.equal(isTableEdited(NO_EDITS, {}), true)
})

test('each room is saved by itself, and one refused does not hold the rest', async () => {
  const sent: [number, number | undefined][] = []
  const send = async (id: number, body: { revision?: number }) => {
    sent.push([id, body.revision])
    if (id === 2) throw new Error('busy')
    return { ...edited(id).get(id)!.room, revision: 50 + id }
  }
  const { rooms, refused } = await saveEach(edited(1, 2, 3), send, () => false)
  assert.deepEqual(sent, [
    [1, 10],
    [2, 20],
    [3, 30],
  ])
  assert.deepEqual(rooms.map(({ revision }) => revision), [51, 53])
  assert.deepEqual(refused.map(({ room: { id }, why }) => [id, (why as Error).message]), [[2, 'busy']])
})

test('leaving the page stops the rooms that were not sent yet', async () => {
  const sent: number[] = []
  await saveEach(
    edited(1, 2, 3),
    async (id) => {
      sent.push(id)
      return room(id, 'saved')
    },
    () => sent.length > 0,
  )
  assert.deepEqual(sent, [1])
})

test('an edit the controller turns out to hold already is no longer unsaved, and another one stays', () => {
  const edits = edited(1, 2)
  const saved = { ...edits.get(1)!.room, revision: 51 }
  const other = { ...edits.get(2)!.base, revision: 52, name: 'Renamed elsewhere' }
  assert.deepEqual([...stillToSave(edits, [saved, other]).keys()], [2])
  assert.equal(stillToSave(edits, [edits.get(1)!.base, other]), edits)
})

test('the order in which the rooms taken along were picked is no change', () => {
  const by = (takes_along: number[]) => ({ ...room(1, 'Hall', [row(lamp(1))]), night: { begins: 'by_itself' as const, key: null, hours: null, dark_minutes: null, takes_along } })
  assert.equal(withEdit(new Map(), by([2, 3]), by([3, 2])).size, 0)
  assert.equal(withEdit(new Map(), by([2, 3]), by([3])).size, 1)
})

test('a pause out of its range is refused with the range', () => {
  assert.deepEqual(typedPause('0,5'), { value: 500 })
  assert.deepEqual(typedPause(''), { value: null })
  assert.deepEqual(typedPause('61'), { refusal: '61 is not taken: 0 to 60 s' })
  assert.deepEqual(typedPause('soon'), { refusal: 'soon is not taken: 0 to 60 s' })
})
