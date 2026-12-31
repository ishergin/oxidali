import type { StatsController } from '../api/types.js'
import { admitUptime, createStripHistory, recordSample, type StripHistory } from './strip-history.js'

export const MIB = 1024 ** 2

export type ProcessorSample = { uptimeMs: number; core0: number; core1: number }
export type MemorySample = { uptimeMs: number; freeBytes: number }

export type ControllerReading = Pick<
  StatsController,
  'uptime_ms' | 'free_heap_bytes' | 'internal_free_bytes' | 'cpu'
>

export type ControllerLoadHistory = {
  processor: StripHistory<ProcessorSample>
  internal: StripHistory<MemorySample>
  psram: StripHistory<MemorySample>
}

export function createControllerLoadHistory(): ControllerLoadHistory {
  return {
    processor: createStripHistory(),
    internal: createStripHistory(),
    psram: createStripHistory(),
  }
}

export function psramFreeBytes(
  c: Pick<ControllerReading, 'free_heap_bytes' | 'internal_free_bytes'>,
): number | null {
  if (c.free_heap_bytes === null || c.internal_free_bytes === null) return null
  return Math.max(0, c.free_heap_bytes - c.internal_free_bytes)
}

export function scaleTopBytes(samples: readonly MemorySample[]): number {
  const most = Math.max(...samples.map((sample) => sample.freeBytes))
  let top = MIB
  while (top < most) top *= 2
  return top
}

function absorbMemory(history: StripHistory<MemorySample>, uptimeMs: number, freeBytes: number | null): void {
  if (admitUptime(history, uptimeMs) === 'stale' || freeBytes === null) return
  recordSample(history, { uptimeMs, freeBytes })
}

export function absorbControllerSample(history: ControllerLoadHistory, c: ControllerReading): void {
  const uptimeMs = c.uptime_ms
  absorbMemory(history.internal, uptimeMs, c.internal_free_bytes)
  absorbMemory(history.psram, uptimeMs, psramFreeBytes(c))
  if (admitUptime(history.processor, uptimeMs) === 'stale' || c.cpu === null) return
  recordSample(history.processor, {
    uptimeMs,
    core0: c.cpu.core0_permille,
    core1: c.cpu.core1_permille,
  })
}
