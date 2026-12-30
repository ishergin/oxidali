import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyRow, RoomKey, RoomRowRead } from '../src/api/types.js'
import { leftOut, leftOutText } from '../src/screens/key-room-view.js'
import { type KeyNames, keyCells } from '../src/screens/key-view.js'
import { devicesInRoom, linksInNoRoom, linksInRoom, silentKeys, takenText } from '../src/screens/room-keys-view.js'

const names: KeyNames = {
  lamps: new Map(),
  shorts: new Map(),
  groups: new Map(),
  scenes: new Map([[4, 'evening']]),
  channels: new Map(),
  rooms: new Map([[1, 'hall'], [2, 'bedroom']]),
}
const row = (instance: number, gesture: string, part: Partial<KeyRow>): KeyRow => ({
  instance,
  gesture,
  action: null,
  room: null,
  events_ready: true,
  without_controller: null,
  rules: [],
  ...part,
})
const PUSH_BUTTONS = [0, 1, 2, 3].map((instance_number) => ({ instance_type: 1, instance_number }))
const device = (short: number, name: string | null, rows: KeyRow[]) => ({ short, name, rows, cells: keyCells(PUSH_BUTTONS, 'four_keys', rows) })
const key = (short_address: number, instance: number, gesture: string, verb: RoomKey['verb']): RoomKey => ({ adapter_id: 0, short_address, instance, gesture, verb })

const scene: Partial<KeyRow> = { action: { kind: 'scene', targets: [], scene: 4 } }
const inHall: Partial<KeyRow> = { action: { kind: 'all_off' }, room: { room_id: 1, verb: 'toggle' } }
const byTheDoor = device(5, 'by the door', [row(0, 'short_press', inHall), row(1, 'short_press', scene), row(2, 'short_press', { rules: ['fan'] })])
const keys = [key(5, 0, 'short_press', 'toggle'), key(5, 0, 'long_press_start', 'dim'), key(7, 1, 'short_press', 'off'), key(7, 0, 'short_press', 'on')]
const unknown = () => null

test('the keys of a room stand under their devices, and the other keys of those are counted', () => {
  const [door, sofa] = devicesInRoom(keys, [byTheDoor], (short) => (short === 7 ? 'sofa' : null))
  assert.deepEqual([door.name, door.others], ['by the door', ['K2', 'K3']])
  assert.deepEqual(door.keys.map(({ title, lines }) => [title, lines.map(({ gesture: [, label], does }) => `${label}: ${does}`)]), [
    ['K1', ['press: Room light', 'hold: Dim, other way each time']],
  ])
  assert.deepEqual([sofa.name, sofa.others], ['sofa', []], 'a device that was not read keeps its name')
  assert.deepEqual(sofa.keys.map(({ title }) => title), ['Button 0', 'Button 1'])
  assert.deepEqual(linksInRoom([door]), [{ short: 5, name: 'by the door', text: 'K1' }])
  assert.equal(devicesInRoom(keys.slice(2, 3), [], unknown)[0].name, 'SA 07')
})

test('deleting a room says which keys go silent, each key once', () => {
  assert.equal(silentKeys([]), null)
  assert.deepEqual(silentKeys(devicesInRoom(keys.slice(0, 2), [byTheDoor], unknown)), { title: '1 key will do nothing', text: 'by the door, K1' })
  assert.deepEqual(silentKeys(devicesInRoom(keys, [byTheDoor], unknown)), {
    title: '3 keys will do nothing',
    text: 'by the door, K1; SA 07, Button 0 and Button 1',
  })
})

test('keys of no room are named with what they do, and many of them together', () => {
  assert.deepEqual(linksInNoRoom([byTheDoor], names).map(({ text }) => text), ['K2, scene «evening»', 'K3, rule «fan»'])
  const full = device(6, null, [0, 1, 2].map((instance) => row(instance, 'short_press', scene)))
  assert.deepEqual(linksInNoRoom([full], names), [{ short: 6, name: 'SA 06', text: 'K1, K2, K3, other actions' }])
  const two = device(6, null, [row(0, 'short_press', scene), row(0, 'double_press', scene)])
  assert.deepEqual(linksInNoRoom([two], names).map(({ text }) => text), ['K1, other actions'])
  const mixed = device(6, null, [row(0, 'short_press', inHall), row(0, 'double_press', scene)])
  assert.deepEqual(linksInNoRoom([mixed], names), [], 'a key that leads a room is listed in the room')
})

test('a key is taken by another action or another room, not by its own', () => {
  assert.equal(takenText(undefined, 1, names), null)
  assert.equal(takenText(row(0, 'short_press', { rules: ['fan'] }), 1, names), null)
  assert.equal(takenText(row(0, 'short_press', inHall), 1, names), null)
  assert.equal(takenText(row(0, 'short_press', inHall), 2, names), 'Room light, hall')
  assert.equal(takenText(row(0, 'short_press', { action: { kind: 'all_off' } }), 1, names), 'All off, leaving home')
})

const light = (target: RoomRowRead['target'], usual: number | null): RoomRowRead => ({ target, usual, night: null, pause_ms: null, missing: false, elsewhere: [] })
const lamp = (id: number) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id })

test('a button holds eight lights of a room, those that come on first, and no channel', () => {
  const channel = light({ scope: 'cluster_channel', id: 2 }, 80)
  assert.deepEqual(leftOut({ rows: [light(lamp(1), 200), channel, light(lamp(2), null)] }), [channel])
  const rows = Array.from({ length: 10 }, (_, id) => light(lamp(id), id === 0 ? null : 200))
  assert.deepEqual(leftOut({ rows }), [rows[0], rows[9]])
})

test('what a button leaves out is named, and counted when it is much', () => {
  assert.equal(leftOutText([]), null)
  assert.equal(leftOutText(['terrace']), 'It holds 8 lights and reaches no cluster channel: terrace is left out.')
  assert.equal(leftOutText(['a', 'b']), 'It holds 8 lights and reaches no cluster channel: a, b are left out.')
  assert.equal(leftOutText(['a', 'b', 'c', 'd']), 'It holds 8 lights and reaches no cluster channel: 4 lights are left out.')
})
