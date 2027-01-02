import assert from 'node:assert/strict'
import test from 'node:test'

import { sendLine } from '../src/last-sent.js'
import { type GroupSlots, INSTANCE_TIMERS, typedGroup, typedTimer, withEventToggled, withGroupIn } from '../src/screens/instance-edits.js'

test('toggling an event leaves the other bits and bytes as they are', () => {
  assert.deepEqual(withEventToggled([0b10010, 7, 1], 1), [0b10000, 7, 1])
  assert.deepEqual(withEventToggled([], 2), [0b100])
})

test('a typed instance group is a number of 0 to 31, or none', () => {
  assert.deepEqual(typedGroup(' 31 '), { value: 31 })
  assert.deepEqual(typedGroup(''), { value: null })
  assert.deepEqual(typedGroup('—'), { value: null })
  for (const raw of ['32', '-1', '1.5', 'hall']) assert.deepEqual(typedGroup(raw), { refusal: `${raw} is not taken: 0 to 31` }, raw)
})

test('a timer of an instance is a whole number of its steps within the standard table', () => {
  const [short, double, repeat, stuck] = INSTANCE_TIMERS
  assert.deepEqual(typedTimer('500', short), { value: 500 })
  assert.deepEqual(typedTimer('510', short), { refusal: '510 is not taken: 20 to 5100 in steps of 20' })
  assert.deepEqual(typedTimer('0', double), { value: 0 })
  assert.deepEqual(typedTimer('80', double), { refusal: '80 is not taken: 0 for off, or 100 to 2000 in steps of 20' })
  assert.deepEqual(typedTimer('0', repeat), { refusal: '0 is not taken: 100 to 2000 in steps of 20' })
  assert.deepEqual(typedTimer('4', stuck), { refusal: '4 is not taken: 5 to 255' })
  assert.deepEqual(typedTimer('', stuck), { refusal: 'a number is needed: 5 to 255' })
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
