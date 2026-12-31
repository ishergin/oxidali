import assert from 'node:assert/strict'
import test from 'node:test'

import {
  absorbControllerSample,
  createControllerLoadHistory,
  MIB,
  psramFreeBytes,
  scaleTopBytes,
} from '../src/components/controller-load-history.js'
import { STRIP_WINDOW_MS } from '../src/components/strip-history.js'

function reading(uptimeMs: number, core0: number | null, internalFree = 300_000, heapFree = 25_300_000) {
  return {
    uptime_ms: uptimeMs,
    free_heap_bytes: heapFree,
    internal_free_bytes: internalFree,
    cpu:
      core0 === null
        ? null
        : { core0_permille: core0, core1_permille: core0 / 2, core0_peak_permille: 900, core1_peak_permille: 800 },
  }
}

test('one snapshot is one point of each strip, and the PSRAM is what the heap has beside the internal pool', () => {
  const history = createControllerLoadHistory()
  absorbControllerSample(history, reading(5_000, 60))
  absorbControllerSample(history, reading(5_000, 90))

  assert.deepEqual(history.processor.ring, [{ uptimeMs: 5_000, core0: 60, core1: 30 }])
  assert.deepEqual(history.internal.ring, [{ uptimeMs: 5_000, freeBytes: 300_000 }])
  assert.deepEqual(history.psram.ring, [{ uptimeMs: 5_000, freeBytes: 25_000_000 }])
})

test('a processor not measured yet leaves no point while the memory already has one', () => {
  const history = createControllerLoadHistory()
  absorbControllerSample(history, reading(1_000, null))
  absorbControllerSample(history, reading(6_000, 40))

  assert.deepEqual(history.processor.ring.map((s) => s.uptimeMs), [6_000])
  assert.deepEqual(history.internal.ring.map((s) => s.uptimeMs), [1_000, 6_000])
})

test('a restart clears every strip, the processor one before its first reading too', () => {
  const history = createControllerLoadHistory()
  absorbControllerSample(history, reading(600_000, 60))
  absorbControllerSample(history, reading(1_000, null))

  assert.deepEqual(history.processor.ring, [])
  assert.deepEqual(history.internal.ring.map((s) => s.uptimeMs), [1_000])
  assert.deepEqual(history.psram.ring.map((s) => s.uptimeMs), [1_000])
})

test('a point older than the window leaves, one exactly at its edge stays', () => {
  const history = createControllerLoadHistory()
  absorbControllerSample(history, reading(1_000, 10))
  absorbControllerSample(history, reading(2_000, 20))
  absorbControllerSample(history, reading(2_000 + STRIP_WINDOW_MS, 30))

  assert.deepEqual(history.processor.ring.map((s) => s.core0), [20, 30])
})

test('a build that measures nothing has no PSRAM figure and no points', () => {
  const nothing = { uptime_ms: 5_000, free_heap_bytes: null, internal_free_bytes: null, cpu: null }
  const history = createControllerLoadHistory()
  absorbControllerSample(history, nothing)

  assert.equal(psramFreeBytes(nothing), null)
  assert.deepEqual([history.processor.ring, history.internal.ring, history.psram.ring], [[], [], []])
})

test('the PSRAM axis tops at the first power of two that holds the most ever seen in the window', () => {
  const top = (...free: number[]) => scaleTopBytes(free.map((freeBytes, i) => ({ uptimeMs: i, freeBytes })))

  assert.equal(top(24 * MIB, 23 * MIB), 32 * MIB)
  assert.equal(top(16 * MIB), 16 * MIB)
  assert.equal(top(16 * MIB + 1), 32 * MIB)
  assert.equal(top(1_000), MIB)
})
