import assert from 'node:assert/strict'
import test from 'node:test'

import { applyBar, barCount, boundLamps, differ } from '../src/screens/apply-bar.js'

const bound = boundLamps([
  { virtual_lamp_id: 1, binding: { physical_short_address: 4 } },
  { virtual_lamp_id: 2, binding: null },
])

test('pending edits are what the bar applies', () => {
  const rows = [{ virtual_lamp_id: 1, differs: true }]
  assert.deepEqual(applyBar(2, rows, bound), { kind: 'edits', count: 2 })
})

test('a bound row that still differs from its gear keeps an apply after the edits are saved', () => {
  const rows = [
    { virtual_lamp_id: 1, differs: true },
    { virtual_lamp_id: 2, differs: true },
  ]
  assert.deepEqual(applyBar(0, rows, bound), { kind: 'retry', count: 1 })
})

test('an unbound lamp has no gear to program, so it offers no apply', () => {
  assert.equal(applyBar(0, [{ virtual_lamp_id: 2, differs: true }], bound), null)
  assert.equal(applyBar(0, [{ virtual_lamp_id: 1, differs: false }], bound), null)
})

test('the bar counts one and many in words', () => {
  assert.equal(barCount({ kind: 'edits', count: 1 }), '1 pending edit')
  assert.equal(barCount({ kind: 'edits', count: 3 }), '3 pending edits')
  assert.equal(`${barCount({ kind: 'retry', count: 1 })} ${differ(1)}`, '1 row differs')
  assert.equal(`${barCount({ kind: 'retry', count: 2 })} ${differ(2)}`, '2 rows differ')
})
