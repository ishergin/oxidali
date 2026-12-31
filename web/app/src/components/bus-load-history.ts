import { deltaOf } from '../counter-delta.js'
import { admitUptime, createStripHistory, recordSample, type StripHistory } from './strip-history.js'

export type BusLoadSample = {
  uptimeMs: number
  load: number
  own: number
  collisions: number
}

export type BusLoadHistory = StripHistory<BusLoadSample> & { lastCollisions: number | null }

export type BusLoadDiagnostic = {
  uptime_ms: number
  dali_wire: {
    wire_ticks_total: number
    load_permille: number
    load_own_permille: number
    collisions: number
  }
}

export function createBusLoadHistory(): BusLoadHistory {
  return { ...createStripHistory<BusLoadSample>(), lastCollisions: null }
}

export function busLoadMeasured(diag: Pick<BusLoadDiagnostic, 'dali_wire'>): boolean {
  return diag.dali_wire.wire_ticks_total > 0
}

export function absorbBusLoadSample(history: BusLoadHistory, diag: BusLoadDiagnostic): void {
  const arrival = admitUptime(history, diag.uptime_ms)
  if (arrival === 'stale') return
  if (arrival === 'rebooted') history.lastCollisions = null
  if (!busLoadMeasured(diag)) return
  const total = diag.dali_wire.collisions
  const collisions =
    history.lastCollisions === null ? 0 : deltaOf(total, history.lastCollisions)
  history.lastCollisions = total
  recordSample(history, {
    uptimeMs: diag.uptime_ms,
    load: diag.dali_wire.load_permille,
    own: diag.dali_wire.load_own_permille,
    collisions,
  })
}
