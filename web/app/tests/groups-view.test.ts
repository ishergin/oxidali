import assert from 'node:assert/strict'
import test from 'node:test'

import { cellsToSave, dropLocked, gearDiffers, groupLocks, isPopoverLeft, linkedRefusal, lockHint, lockHref, lockLabel, lockNote } from '../src/screens/groups-view.js'

test('a row differs from its gear when any group does', () => {
  assert.equal(gearDiffers({ desired: [true, false, true], applied: [true, false, true] }), false)
  assert.equal(gearDiffers({ desired: [true, true, false], applied: [true, false, true] }), true)
})

const mark = (nonce: number) => ({ generation: 1, nonce })

test('a group in a channel part is locked and labelled by its link: live, left over, or not heard', () => {
  const parts = [
    { adapter: 0, group: 3, record: { number: 2, birth_mark: mark(7) }, link: 'live' as const, taken: false },
    { adapter: 0, group: 5, record: { number: 0, birth_mark: mark(9) }, link: 'orphan' as const, taken: false },
    { adapter: 0, group: 8, record: { number: 40, birth_mark: mark(4) }, link: 'unknown' as const, taken: false },
    { adapter: 1, group: 6, record: { number: 2, birth_mark: mark(7) }, link: 'live' as const, taken: false },
  ]
  const locks = groupLocks(0, parts, [{ number: 2, name: 'Corridor' }, { number: 0, name: 'New' }])
  assert.deepEqual([...locks.keys()], [3, 5, 8])
  assert.equal(lockLabel(locks.get(3)!), 'CH2 · Corridor')
  assert.equal(lockHref(locks.get(3)!), '#/cluster/channels/2')
  assert.equal(lockLabel(locks.get(5)!), 'CH0 · left over')
  assert.equal(lockHref(locks.get(5)!), '#/cluster')
  assert.equal(lockLabel(locks.get(8)!), 'CH40 · not heard')
  assert.equal(lockHref(locks.get(8)!), '#/cluster')
})

test('the hint names every closed group, taken or linked, and sends its lamps to the channel', () => {
  assert.equal(lockHint(new Map()), null)
  const one = lockHint(new Map([[3, { channel: 2, name: 'Corridor', link: 'live' as const, taken: true }]]))!
  assert.match(one, /^G3 was taken for cluster channel CH2 · Corridor\. A group in a channel, taken or linked/)
  assert.match(one, /no tick changes and no rename/)
  const two = lockHint(
    new Map([
      [5, { channel: 5, name: 'Hall', link: 'live' as const, taken: false }],
      [3, { channel: 2, name: 'Corridor', link: 'live' as const, taken: true }],
    ]),
  )!
  assert.match(two, /^G3 was taken for cluster channel CH2 · Corridor and G5 is linked to CH5 · Hall\./)
  assert.match(two, /changed in the channel's row on Control → Cluster/)
  assert.match(lockNote({ channel: 5, name: 'Hall', link: 'live', taken: false }), /its lamps are edited in the channel, written into this group itself/)
  assert.match(lockNote({ channel: 2, name: 'Corridor', link: 'live', taken: true }), /^Taken for cluster channel CH2 · Corridor/)
})

test('409 cluster_group_linked is told in words with the channel it names; other errors are not', () => {
  const e = Object.assign(new Error('cluster_group_linked'), { status: 409, code: 'conflict', body: { channel: 5, group_id: 4 } })
  assert.deepEqual(linkedRefusal(e, null), {
    text: 'Not saved: G4 is in cluster channel CH5, so its lamps and name are changed in the channel, not here.',
    channel: 5,
  })
  assert.equal(linkedRefusal(Object.assign(new Error('x'), { status: 409 }), 3), null)
  assert.equal(linkedRefusal(new Error('cluster_group_linked'), 3), null)
})

test('an unsaved tick in a column that closes leaves the draft; others stay', () => {
  const locks = new Map([[3, { channel: 2, name: 'Corridor', link: 'live' as const, taken: false }]])
  const edits = new Map([
    ['0:3', true],
    ['1:3', false],
    ['0:4', true],
  ])
  assert.deepEqual([...dropLocked(edits, locks).keys()], ['0:4'])
  const open = new Map([['0:4', true]])
  assert.equal(dropLocked(open, locks), open)
})

test('a tick the matrix already holds is no edit, and one in a closed column is dropped', () => {
  const locks = new Map([[3, { channel: 2, name: 'Corridor', link: 'live' as const, taken: false }]])
  const rows = [{ virtual_lamp_id: 7, desired: [true, false, false, false] }]
  const edits = new Map([
    ['7:0', true],
    ['7:1', true],
    ['7:3', true],
  ])
  assert.deepEqual([...cellsToSave(edits, rows, locks)], [['7:1', true]])
})

test('the popover of a group stays open while the focus is in it or a name is half typed', () => {
  assert.equal(isPopoverLeft(false, true), false)
  assert.equal(isPopoverLeft(true, false), false)
  assert.equal(isPopoverLeft(false, false), true)
})
