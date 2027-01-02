import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyRow, MasterSwitch, RoomKey, RoomRowRead } from '../src/api/types.js'
import { leftOut, leftOutText } from '../src/screens/key-room-view.js'
import { type KeyNames, keyCells, masterText } from '../src/screens/key-view.js'
import { choiceToOffer, devicesInRoom, emptyText, ledBody, ledMaster, ledRoom, linksInNoRoom, linksInRoom, silentKeys, takenText, verbToOffer, waysOf } from '../src/screens/room-keys-view.js'
import { ALONE } from './room-fixtures.js'

const names: KeyNames = {
  lamps: new Map(),
  shorts: new Map(),
  groups: new Map(),
  scenes: new Map([[4, 'evening']]),
  channels: new Map(),
  rooms: new Map([[1, 'hall'], [2, 'bedroom']]),
  masters: new Map([[2, 'ground floor']]),
}
const row = (instance: number, gesture: string, part: Partial<KeyRow>): KeyRow => ({
  instance,
  gesture,
  action: null,
  room: null,
  master: null,
  events_ready: true,
  without_controller: null,
  rules: [],
  ...part,
})
const PUSH_BUTTONS = [0, 1, 2, 3].map((instance_number) => ({ instance_type: 1, instance_number }))
const device = (short: number, name: string | null, rows: KeyRow[]) => ({ short, name, rows, cells: keyCells(PUSH_BUTTONS, 'four_keys', rows) })
const key = (short_address: number, instance: number, gesture: string, verb: RoomKey['verb']): RoomKey => ({ adapter_id: 0, short_address, instance, gesture, verb, button_copy: null })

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

test('a key that does something else besides the room loses only the room', () => {
  const both = device(5, 'by the door', [row(0, 'short_press', inHall), row(0, 'double_press', scene), row(1, 'short_press', { ...inHall, rules: ['fan'] })])
  const led = [key(5, 0, 'short_press', 'toggle'), key(5, 1, 'short_press', 'toggle')]
  assert.deepEqual(silentKeys(devicesInRoom(led, [both], unknown)), { title: '2 keys lose this room', text: 'by the door, K1 and K2; the other actions stay' })
  assert.deepEqual(silentKeys(devicesInRoom(led.slice(1), [both], unknown)), { title: '1 key loses this room', text: 'by the door, K2; the other actions stay' })
  const mixed = devicesInRoom([...led.slice(0, 1), key(7, 0, 'short_press', 'on')], [both], unknown)
  assert.deepEqual(silentKeys(mixed), { title: '1 key will do nothing', text: 'SA 07, Button 0; by the door, K1 loses only this room' })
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

test('a key of the whole house leads no room and is named with what it does', () => {
  const house: Partial<KeyRow> = { room: { room_id: null, verb: 'good_night' } }
  assert.deepEqual(linksInNoRoom([device(6, 'exit', [row(0, 'long_press_start', house)])], names).map(({ text }) => text), ['K1, good night, the whole house'])
  const mixed = device(6, null, [row(0, 'short_press', inHall), row(0, 'long_press_start', house)])
  assert.deepEqual(linksInNoRoom([mixed], names), [])
})

test('a chosen key is offered what it does now, or else the light and for a hold dimming', () => {
  assert.deepEqual([choiceToOffer('short_press', null), choiceToOffer('long_press_start', null)], ['room', 'room_dim'])
  assert.deepEqual([choiceToOffer('long_press_start', 'toggle'), choiceToOffer('short_press', 'good_night')], ['room', 'good_night'])
  assert.deepEqual([choiceToOffer('long_press_start', 'dim_up'), choiceToOffer('long_press_start', 'dim_down')], ['room_dim_up', 'room_dim_down'])
})

test('a key is taken by another action or another room, not by its own', () => {
  assert.equal(takenText(undefined, false, names), null)
  assert.equal(takenText(row(0, 'short_press', { rules: ['fan'] }), false, names), null)
  assert.equal(takenText(row(0, 'short_press', inHall), true, names), null)
  assert.equal(takenText(row(0, 'short_press', inHall), false, names), 'Room light, hall')
  assert.equal(takenText(row(0, 'short_press', { action: { kind: 'all_off' } }), false, names), 'All off, leaving home')
})

const alone: Partial<KeyRow> = {
  without_controller: { action: { repeats: false, condition: { kind: 'always' }, lit: [{ command: 'off', target: { scope: 'broadcast' } }], dark: [] }, same: false, simpler: false, outdated: false, unknown_lamp: false },
}

test('what the button does alone is taken too, and a key that takes the room does the same alone', () => {
  assert.equal(takenText(row(0, 'short_press', alone), false, names), 'Off, all lamps when the controller is silent')
  const room = { room: { room_id: 1, verb: 'toggle' } } as const
  assert.deepEqual(ledBody(room, undefined, false), { ...room })
  assert.deepEqual(ledBody(room, row(0, 'short_press', alone), false), { ...room }, 'nothing is replaced unasked')
  assert.deepEqual(ledBody(room, row(0, 'short_press', alone), true), { ...room, replace: true, without_controller: { same: true } })
  assert.deepEqual(ledBody(room, row(0, 'short_press', scene), true), { ...room, replace: true })
})

test('a room without keys says why', () => {
  const wall = { all: [1], read: true, error: null }
  const roomOf = (rows: RoomRowRead[]) => ledRoom({ id: 1, rows, keys: [] })
  const hall = roomOf([light(lamp(1), 200)])
  assert.match(emptyText(roomOf([]), wall), /once the room holds a light/)
  assert.equal(emptyText(hall, wall), 'No key switches this room yet.')
  assert.match(emptyText(roomOf([light(lamp(1), null)]), wall), /only put it out or dim it/)
  assert.equal(emptyText(hall, { ...wall, read: false }), 'Loading the buttons…')
  assert.equal(emptyText(hall, { all: [], read: false, error: 'no answer' }), 'The buttons could not be read: no answer')
  assert.match(emptyText(hall, { ...wall, all: [] }), /No button is known yet/)
})

test('a key of a master switch is offered the ways its list has, and is not one of no room', () => {
  const floor: MasterSwitch = {
    id: 2,
    revision: 7,
    name: 'ground floor',
    pause_ms: 0,
    night: 'nowhere',
    rows: [{ target: { scope: 'room', id: 1 }, off: { kind: 'off' }, on: { kind: 'by_the_table' }, pause_ms: null, missing: false }],
    part_of: [],
    keys: [key(5, 0, 'short_press', 'off')],
  }
  const led = ledMaster(floor, [floor])
  const pressed = row(0, 'short_press', { action: { kind: 'all_off' }, master: { master_id: 2, verb: 'off' } })
  assert.deepEqual([led.verbOf(pressed), led.verbOf({ ...pressed, master: { master_id: 3, verb: 'off' } }), led.verbOf(undefined)], ['off', null, null])
  assert.deepEqual([led.offer(null), led.offer('off')], ['toggle', 'off'])
  assert.deepEqual(led.body('on'), { master: { master_id: 2, verb: 'on' } })
  const dark: MasterSwitch = { ...floor, rows: [{ ...floor.rows[0], on: { kind: 'leave_alone' } }] }
  assert.deepEqual([ledMaster(dark, [dark]).offer(null), ledMaster(dark, [dark]).ways.map(([way]) => way)], ['off', ['off']])
  const wall = { all: [1], read: true, error: null }
  assert.equal(emptyText(led, wall), 'No key turns this master switch yet.')
  assert.match(emptyText(ledMaster({ ...floor, rows: [] }, []), wall), /once the list holds a row/)
  const [door] = devicesInRoom(floor.keys, [device(5, 'by the door', [pressed])], unknown, masterText)
  assert.deepEqual(door.keys.map(({ lines }) => lines.map(({ does }) => does)), [['Master switch, only off']])
  assert.deepEqual(silentKeys([{ ...door, others: [] }], 'master switch'), { title: '1 key will do nothing', text: 'by the door, K1' })
  assert.deepEqual(linksInNoRoom([device(5, 'by the door', [pressed])], names), [], 'it is listed with the master switches')
  assert.equal(takenText(pressed, false, names), 'Master switch, only off, ground floor')
})

test('a room tells a key of its own from the key of another one', () => {
  const led = ledRoom({ id: 1, rows: [light(lamp(1), 200)], keys: [] })
  assert.deepEqual([led.verbOf(row(0, 'short_press', inHall)), led.verbOf(row(0, 'short_press', { room: { room_id: 2, verb: 'on' } }))], ['toggle', null])
  assert.deepEqual([led.body('off'), led.isARoom], [{ room: { room_id: 1, verb: 'off' } }, true])
})

const light = (target: RoomRowRead['target'], usual: number | null): RoomRowRead => ({ target, usual, night: null, pause_ms: null, nightlight: false, ...ALONE, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false })
const lamp = (id: number) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id })

test('a button holds eight lights of a room, those that come on first, and no channel', () => {
  const channel = light({ scope: 'cluster_channel', id: 2 }, 80)
  assert.deepEqual(leftOut({ rows: [light(lamp(1), 200), channel, light(lamp(2), null)] }), [channel])
  const rows = Array.from({ length: 10 }, (_, id) => light(lamp(id), id === 0 ? null : 200))
  assert.deepEqual(leftOut({ rows }), [rows[0], rows[9]])
  const dark = rows.map((row) => ({ ...row, usual: null }))
  assert.deepEqual(leftOut({ rows: dark }), dark.slice(8), 'where nothing comes on, the first ones are taken')
  const strip = { ...light(lamp(20), 200), comes_on_with: { own: false, others: [{ source: { scope: 'room' as const, id: 2 }, when: 'always' as const }] } }
  assert.deepEqual(leftOut({ rows: [strip, ...rows.slice(0, 9)] }), [rows[0]], 'a light its room does not switch is nothing to hold')
})

test('what a button leaves out is named, and counted when it is much', () => {
  assert.equal(leftOutText([]), null)
  assert.equal(leftOutText(['terrace']), 'It holds 8 lights and reaches no cluster channel: terrace is left out.')
  assert.equal(leftOutText(['a', 'b']), 'It holds 8 lights and reaches no cluster channel: a, b are left out.')
  assert.equal(leftOutText(['a', 'b', 'c', 'd']), 'It holds 8 lights and reaches no cluster channel: 4 lights are left out.')
})

test('a key of a room where nothing comes on any more is offered only what is left', () => {
  const light = (usual: number | null) => ({ rows: [{ usual } as RoomRowRead] })
  assert.deepEqual(waysOf(light(100)).map(([way]) => way), ['toggle', 'on', 'off'])
  assert.deepEqual(waysOf(light(null)).map(([way]) => way), ['off'])
  assert.deepEqual([verbToOffer(light(100), 'on'), verbToOffer(light(100), 'usual_on'), verbToOffer(light(100), 'dim'), verbToOffer(light(100), null)], ['on', 'usual_on', 'toggle', 'toggle'])
  assert.deepEqual((['good_night', 'dim_up', 'dim_down'] as const).map((verb) => verbToOffer(light(100), verb)), ['toggle', 'toggle', 'toggle'])
  assert.deepEqual([verbToOffer(light(null), 'toggle'), verbToOffer(light(null), 'off'), verbToOffer(light(null), null)], ['off', 'off', 'off'])
})
