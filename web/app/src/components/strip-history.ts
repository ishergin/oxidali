export const STRIP_WINDOW_MS = 5 * 60_000
const RING_CAPACITY = 180
const REBOOT_GAP_MS = 90_000

export type StripSample = { uptimeMs: number }

export type StripHistory<S extends StripSample> = {
  ring: S[]
  lastUptime: number | null
  rebootCandidateUptime: number | null
}

export type Arrival = 'stale' | 'next' | 'rebooted'

export function createStripHistory<S extends StripSample>(): StripHistory<S> {
  return { ring: [], lastUptime: null, rebootCandidateUptime: null }
}

function confirmsReboot<S extends StripSample>(history: StripHistory<S>, uptime: number): boolean {
  const last = history.lastUptime
  if (last === null || uptime >= last) return false
  if (uptime + REBOOT_GAP_MS < last) return true
  const candidate = history.rebootCandidateUptime
  history.rebootCandidateUptime = uptime
  return candidate !== null && uptime > candidate
}

export function admitUptime<S extends StripSample>(history: StripHistory<S>, uptime: number): Arrival {
  const rebooted = confirmsReboot(history, uptime)
  if (!rebooted && history.lastUptime !== null && uptime <= history.lastUptime) return 'stale'
  if (rebooted) history.ring = []
  history.rebootCandidateUptime = null
  history.lastUptime = uptime
  return rebooted ? 'rebooted' : 'next'
}

export function recordSample<S extends StripSample>(history: StripHistory<S>, sample: S): void {
  history.ring.push(sample)
  const horizon = sample.uptimeMs - STRIP_WINDOW_MS
  while (history.ring.length > RING_CAPACITY || history.ring[0].uptimeMs < horizon) {
    history.ring.shift()
  }
}
