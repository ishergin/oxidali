import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyRow, RoomKey } from '../src/api/types.js'
import { buttonNames, copiesOfMasters, copiesOfRooms, copiesToClear, leftTitle, stillRefused, waitingTitle, writeEach, writeText } from '../src/screens/button-copies-view.js'
import { keyCells } from '../src/screens/key-view.js'

const PUSH_BUTTONS = [0, 1, 2, 3].map((instance_number) => ({ instance_type: 1, instance_number }))
const key = (short_address: number, instance: number, button_copy: RoomKey['button_copy']): RoomKey => ({
  adapter_id: 0,
  short_address,
  instance,
  gesture: 'short_press',
  verb: 'toggle',
  button_copy,
})
const hall = { id: 1, keys: [key(5, 0, 'older'), key(5, 1, 'current'), key(6, 0, null)] }
const bath = { id: 2, keys: [key(5, 2, 'older'), key(7, 0, 'missing')] }
const door = { short: 5, name: 'by the door', rows: [], cells: keyCells(PUSH_BUTTONS, 'four_keys', []) }
const buttons = { devices: [door], nameOf: (short: number) => (short === 7 ? 'sofa' : null) }

test('only the keys whose button holds something else wait, each with the room it leads', () => {
  const copies = copiesOfRooms([hall, bath])
  assert.deepEqual(copies.map(({ key: { short_address, instance }, body }) => [short_address, instance, body]), [
    [5, 0, { room: { room_id: 1, verb: 'toggle' } }],
    [5, 2, { room: { room_id: 2, verb: 'toggle' } }],
    [7, 0, { room: { room_id: 2, verb: 'toggle' } }],
  ])
  assert.equal(buttonNames(copies, buttons), 'by the door and sofa')
  assert.deepEqual(copiesOfRooms([{ id: 1, keys: hall.keys.slice(1) }]), [])
})

test('a strip counts the buttons, not their keys', () => {
  const [one, two, missing] = copiesOfRooms([hall, bath])
  assert.deepEqual([waitingTitle([one, two]), writeText([one, two], 'Write to')], ['1 button holds older levels', 'Write to the button'])
  assert.deepEqual([waitingTitle([one, missing]), writeText([one, missing], 'Clear')], ['2 buttons hold older levels or none', 'Clear the buttons'])
  assert.equal(waitingTitle([missing]), '1 button does not know its room')
  assert.deepEqual([leftTitle([one]), leftTitle([one, missing])], ['1 button still switches what was deleted', '2 buttons still switch what was deleted'])
})

const heldBy = (part: Partial<KeyRow>): KeyRow => ({ instance: 0, gesture: 'short_press', action: null, room: null, master: null, events_ready: true, without_controller: null, rules: [], ...part })
const ownDeed = { same: false, simpler: false, outdated: false, unknown_lamp: false, action: { repeats: false, condition: { kind: 'always' as const }, lit: [], dark: [] } }

test('a key is written only while it still leads the same room the same way', () => {
  const [{ isDue }] = copiesOfRooms([hall])
  assert.equal(isDue(heldBy({ room: { room_id: 1, verb: 'toggle' } })), true)
  assert.equal(isDue(heldBy({ room: { room_id: 1, verb: 'on' } })), false)
  assert.equal(isDue(heldBy({ room: { room_id: 2, verb: 'toggle' } })), false)
  assert.equal(isDue(heldBy({ room: null })), false)
})

test('a key of a master switch is written the same way, and a strip of both says neither', () => {
  const floor = { id: 2, keys: [key(5, 0, 'missing'), key(6, 0, 'current')] }
  const [copy, ...others] = copiesOfMasters([floor])
  assert.deepEqual([copy.body, others], [{ master: { master_id: 2, verb: 'toggle' } }, []])
  assert.equal(copy.isDue(heldBy({ master: { master_id: 2, verb: 'toggle' } })), true)
  assert.equal(copy.isDue(heldBy({ master: { master_id: 2, verb: 'off' } })), false)
  assert.equal(copy.isDue(heldBy({ master: { master_id: 1, verb: 'toggle' } })), false)
  assert.equal(copy.isDue(heldBy({ room: { room_id: 2, verb: 'toggle' } })), false)
  assert.equal(waitingTitle([copy]), '1 button does not know what it switches')
})

test('the keys of a deleted room are cleared, the ones without a copy are left alone', () => {
  const [copy, ...others] = copiesToClear([key(5, 0, 'older'), key(6, 0, null)], [], null)
  assert.deepEqual([copy.body, others], [{ action: null, without_controller: { same: true } }, []])
  assert.equal(copy.isDue(heldBy({ without_controller: ownDeed })), true)
  assert.equal(copy.isDue(heldBy({ without_controller: { ...ownDeed, action: null } })), false, 'someone cleared it')
  assert.equal(copy.isDue(heldBy({ action: { kind: 'all_off' }, without_controller: ownDeed })), false, 'it has work again')
  assert.equal(copy.isDue(heldBy({ room: { room_id: 2, verb: 'on' }, without_controller: ownDeed })), false, 'it leads another room')
})

test('a key with new work and a button that is gone leave the strip of a deleted room', () => {
  const left = [key(5, 0, 'older'), key(5, 1, 'older'), key(7, 0, 'older')]
  const busy = { ...door, rows: [heldBy({ instance: 1, action: { kind: 'all_off' } }), heldBy({ rules: ['fan'] })] }
  const places = (present: number[] | null) => copiesToClear(left, [busy], present).map(({ key: { short_address, instance } }) => [short_address, instance])
  assert.deepEqual(places([5]), [[5, 0]])
  assert.deepEqual(places(null), [[5, 0], [7, 0]], 'nobody has looked at the buttons yet')
})

test('the keys are written one after another, and a refusal does not stop the others', async () => {
  const copies = copiesOfRooms([hall, bath])
  const told: string[] = []
  const write = async ({ key: { short_address, instance } }: (typeof copies)[number]) => {
    told.push(`write ${short_address}/${instance}`)
    return instance === 2 ? 'the button did not confirm it' : null
  }
  const { written, refused } = await writeEach(copies, buttons, write, (index) => told.push(`key ${index}`))
  assert.deepEqual(told, ['key 0', 'write 5/0', 'key 1', 'write 5/2', 'key 2', 'write 7/0'])
  assert.deepEqual(written, [copies[0].key, copies[2].key])
  assert.deepEqual(refused.map(({ name, why }) => `${name}: ${why}`), ['by the door, K3, press: the button did not confirm it'])
  assert.deepEqual(stillRefused(refused, [copies[1]]), refused)
  assert.deepEqual(stillRefused(refused, [copies[0], copies[2]]), [], 'a key that waits no more is told of no more')
})
