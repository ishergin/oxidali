import assert from 'node:assert/strict'
import test from 'node:test'

import { sendLine } from '../src/last-sent.js'
import { type GroupSlots, typedGroup, withEventToggled, withGroupIn } from '../src/screens/instance-edits.js'

test('toggling an event leaves the other bits and bytes as they are', () => {
  assert.deepEqual(withEventToggled([0b10010, 7, 1], 1), [0b10000, 7, 1])
  assert.deepEqual(withEventToggled([], 2), [0b100])
})

test('a typed instance group is a number of 0 to 31, or none', () => {
  assert.equal(typedGroup(' 31 '), 31)
  assert.equal(typedGroup(''), null)
  assert.equal(typedGroup('—'), null)
  for (const raw of ['32', '-1', '1.5', 'hall']) assert.equal(typedGroup(raw), undefined, raw)
})

test('two slots changed one after the other are both in the second write', async () => {
  const stored: GroupSlots = [1, null, null]
  const written: GroupSlots[] = []
  const line = sendLine<GroupSlots>(() => undefined)
  const write = async (groups: GroupSlots) => void written.push(groups)
  const first = line.send(withGroupIn(line.base(stored), 1, 5), write)
  const second = line.send(withGroupIn(line.base(stored), 2, 9), write)
  await Promise.all([first, second])
  assert.deepEqual(written, [
    [1, 5, null],
    [1, 5, 9],
  ])
})
