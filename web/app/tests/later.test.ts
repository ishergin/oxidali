import assert from 'node:assert/strict'
import { mock, test } from 'node:test'

import { later } from '../src/later.js'

test('what was put off is not called after its page is left', () => {
  mock.timers.enable({ apis: ['setTimeout'] })
  const called: string[] = []
  const calls = later()
  calls.after(100, () => called.push('soon'))
  calls.after(500, () => called.push('late'))
  mock.timers.tick(200)
  calls.forget()
  calls.after(100, () => called.push('asked after leaving'))
  mock.timers.tick(1000)
  mock.timers.reset()
  assert.deepEqual(called, ['soon'])
})
