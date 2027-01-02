import assert from 'node:assert/strict'
import { test } from 'node:test'

import { type Choice, optionCode, type OptionGroup, valueOf } from '../src/components/options.js'

const PLAIN: Choice<number | null>[] = [
  [null, '+ add'],
  [7, 'seven'],
]

test('a picked option gives back the value it stands for, null included', () => {
  assert.deepEqual(valueOf(optionCode(null), PLAIN, []), { value: null })
  assert.deepEqual(valueOf(optionCode(7), PLAIN, []), { value: 7 })
})

test('an option of a group gives back the very object that was offered', () => {
  const lamp = { scope: 'virtual_lamp', id: 3 }
  const groups: OptionGroup<typeof lamp | null>[] = [
    { label: 'Groups', options: [{ value: { scope: 'group', id: 3 }, label: 'G3' }] },
    { label: 'Lamps', options: [{ value: lamp, label: 'Hall' }] },
  ]
  assert.equal(valueOf(optionCode({ ...lamp }), [], groups)?.value, lamp)
})

test('a code nobody offered is not a choice', () => {
  assert.equal(valueOf(optionCode(8), PLAIN, []), null)
  assert.equal(valueOf('', PLAIN, []), null)
})
