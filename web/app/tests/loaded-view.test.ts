import assert from 'node:assert/strict'
import test from 'node:test'

import { readingOf } from '../src/components/loaded-view.js'

test('a first read that failed says so, and is not told as loading', () => {
  assert.deepEqual(readingOf('the group matrix', false, '503 unavailable'), {
    kind: 'failed',
    text: 'The group matrix could not be read: 503 unavailable',
  })
  assert.deepEqual(readingOf('the group matrix', false, null), { kind: 'loading', text: 'Loading the group matrix…' })
})

test('a later read that failed keeps what was read and marks it', () => {
  assert.deepEqual(readingOf('the schedule', true, null), { kind: 'read', stale: null })
  assert.deepEqual(readingOf('the schedule', true, 'timeout'), {
    kind: 'read',
    stale: 'The schedule could not be read again: timeout. What is here was read before.',
  })
})

test('a name that starts with its own capitals keeps them', () => {
  assert.equal(readingOf('DALI settings', false, null).kind, 'loading')
  assert.deepEqual(readingOf('DALI settings', false, 'x'), { kind: 'failed', text: 'DALI settings could not be read: x' })
})
