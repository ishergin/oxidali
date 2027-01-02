import assert from 'node:assert/strict'
import test from 'node:test'

import { noticeLook } from '../src/components/notice-view.js'

test('three tones have three looks, and an error is announced', () => {
  const looks = (['note', 'warning', 'error'] as const).map(noticeLook)
  assert.equal(new Set(looks.map((look) => look.class)).size, looks.length)
  assert.deepEqual(looks.map(({ role }) => role), [undefined, undefined, 'alert'])
})
