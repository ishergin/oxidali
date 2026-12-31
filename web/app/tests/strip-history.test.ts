import assert from 'node:assert/strict'
import test from 'node:test'

import { admitUptime, createStripHistory, recordSample } from '../src/components/strip-history.js'

const RING_CAPACITY = 180

test('the same early uptime twice is one late answer repeated, not a restart', () => {
  const history = createStripHistory()
  assert.equal(admitUptime(history, 60_000), 'next')
  assert.equal(admitUptime(history, 20_000), 'stale')
  assert.equal(admitUptime(history, 20_000), 'stale')
  assert.equal(admitUptime(history, 21_000), 'rebooted')
})

test('two late answers with a fresh one between them are not a restart', () => {
  const history = createStripHistory()
  admitUptime(history, 60_000)
  assert.equal(admitUptime(history, 20_000), 'stale')
  assert.equal(admitUptime(history, 62_000), 'next')
  assert.equal(admitUptime(history, 25_000), 'stale')
})

test('a burst of samples keeps the newest up to the capacity', () => {
  const history = createStripHistory()
  for (let uptimeMs = 1; uptimeMs <= RING_CAPACITY + 1; uptimeMs += 1) recordSample(history, { uptimeMs })

  assert.equal(history.ring.length, RING_CAPACITY)
  assert.equal(history.ring[0].uptimeMs, 2)
})
