import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonMode, KeyRow } from '../src/api/types.js'
import type { KeyNames } from '../src/screens/key-view.js'
import { type KeyReads, readCells, readSetOnKeys, setOnKeys, unreadText } from '../src/screens/set-on-keys.js'

const names: KeyNames = {
  lamps: new Map(),
  shorts: new Map(),
  groups: new Map([[3, 'hall']]),
  scenes: new Map(),
  channels: new Map(),
  rooms: new Map([[1, 'bedroom']]),
  masters: new Map(),
}
const hall = { scope: 'group', adapter_id: 0, id: 3 } as const
const set = (instance: number, gesture: string, action: KeyRow['action']): KeyRow => ({
  instance,
  gesture,
  action,
  room: null,
  master: null,
  events_ready: true,
  without_controller: null,
  rules: [],
})
const button = (short_address: number) => ({ short_address, product: 'db4b' as const })
const panel = (short_address: number) => ({ short_address, product: null })

function world(mode: ButtonMode | null, rows: KeyRow[], types = [2, 1, 1]): KeyReads {
  const instances = types.map((instance_type, instance_number) => ({ instance_type, instance_number }))
  return {
    device: async () => ({ name: 'by the door', instances }) as Awaited<ReturnType<KeyReads['device']>>,
    mode: async () => ({ works: mode, wiring: 'encoder_with_push_and_key' }),
    keys: async () => rows,
  }
}

test('every action set on a key or a knob is listed with its button and its lamps', async () => {
  const rows = [
    set(0, 'turn', { kind: 'turn_brightness', targets: [hall] }),
    set(1, 'short_press', { kind: 'toggle', targets: [hall], level: null }),
    set(2, 'long_press_start', { kind: 'all_off' }),
    set(2, 'short_press', null),
  ]
  assert.deepEqual(setOnKeys((await readSetOnKeys([button(2)], world('spare', rows))).devices, names), [
    { short: 2, key: 'by the door: Knob turn', does: 'Brightness, hall' },
    { short: 2, key: 'by the door: Push press', does: 'On / off, hall' },
    { short: 2, key: 'by the door: K4 hold', does: 'All off, leaving home' },
  ])
})

test('a button that acts itself is not on the list', async () => {
  const rows = [set(1, 'short_press', { kind: 'all_off' })]
  assert.deepEqual(await readSetOnKeys([button(2)], world('autonomous', rows)), { devices: [], unread: [] })
  assert.equal((await readSetOnKeys([button(2)], world('events_only', rows))).devices.length, 1)
})

test('a button of another maker is listed without asking for its settings', async () => {
  const rows = [set(1, 'short_press', { kind: 'all_off' })]
  const reads = { ...world(null, rows, [3, 1]), mode: () => Promise.reject(new Error('it has none')) }
  const [only] = setOnKeys((await readSetOnKeys([panel(5)], reads)).devices, names)
  assert.equal(only.key, 'by the door: Button 1 press')
})

test('a button that cannot be read is named, and the others are listed', async () => {
  const rows = [set(1, 'short_press', { kind: 'all_off' })]
  const reads = world('spare', rows)
  const keys = (short: number) => (short === 2 ? Promise.reject(new Error('gone')) : reads.keys(short))
  const found = await readSetOnKeys([button(2), button(4)], { ...reads, keys })
  assert.deepEqual(found.devices.map(({ short }) => short), [4])
  assert.equal(unreadText(found.unread), 'The keys of SA 2 could not be read.')
  assert.equal(unreadText([]), null)
})

test('a key of a room is listed by the room', async () => {
  const rows = [{ ...set(1, 'short_press', { kind: 'all_off' }), room: { room_id: 1, verb: 'toggle' as const } }]
  assert.deepEqual(setOnKeys((await readSetOnKeys([button(2)], world('spare', rows))).devices, names).map(({ does }) => does), ['Room light, bedroom'])
})

test('only the asked rows are read, and the keys of a device are named without them', async () => {
  const ruled = { ...set(1, 'short_press', null), rules: ['guests'] }
  assert.deepEqual((await readSetOnKeys([button(2)], world('spare', [ruled]))).devices, [])
  assert.equal((await readSetOnKeys([button(2)], world('spare', [ruled]), (row) => row.rules.length > 0)).devices.length, 1)
  assert.deepEqual((await readCells(button(2), world('spare', []))).map(({ title }) => title), ['Knob', 'Push', 'K4'])
})
