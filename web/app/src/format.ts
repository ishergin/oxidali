import type {
  Attributes,
  BankReading,
  CapabilityFlags,
  DaliWireCounters,
  MemoryBusUnit,
  MemoryDiagnostics,
  MemoryEnergy,
  MemoryLuminaire,
  ObservedValue,
  Operation,
  RuntimeState,
} from './api/types.js'

export const ADAPTER = 0

export const GROUP_COUNT = 16
export const SCENE_COUNT = 16
export const LEVEL_MAX = 254
export const SCENE_MASK = 255
export const PERMILLE_FULL = 1000

const INTERNAL_PRESSURE_ALERT_BYTES = 12 * 1024

const LEVELS_PER_DECADE = 253 / 3
const FULL_SHARE = 100
const WHOLE_PERCENT_FROM = 9.95

export function lightShare(level: number): string {
  if (level === 0) return 'off'
  const share = FULL_SHARE * 10 ** ((level - LEVEL_MAX) / LEVELS_PER_DECADE)
  return `${share < WHOLE_PERCENT_FROM ? Number(share.toFixed(1)) : Math.round(share)} %`
}

export function clampInt(raw: string, lo: number, hi: number, fallback: number): number {
  const n = Number.parseInt(raw, 10)
  return Number.isNaN(n) ? fallback : Math.min(hi, Math.max(lo, n))
}

export function steppedLevel(
  state: Pick<RuntimeState, 'power' | 'level'>,
  step: number,
  least: number,
  most: number,
): number | null {
  if (state.level === null) return null
  const from = state.power === 'off' ? 0 : state.level
  if (from === 0 && step < 0) return null
  const next = Math.min(most, Math.max(least, from + step))
  return (next - from) * step > 0 ? next : null
}

export const percentOf = (permille: number) => Math.round(permille / 10)

export const kib = (bytes: number) => (bytes / 1024).toFixed(1)
export const mib = (bytes: number) => (bytes / 1024 ** 2).toFixed(2)

export const internalIsTight = (freeBytes: number) => freeBytes < INTERNAL_PRESSURE_ALERT_BYTES

export const hex2 = (n: number) => `0x${n.toString(16).toUpperCase().padStart(2, '0')}`
export const hex4 = (n: number) => `0x${n.toString(16).toUpperCase().padStart(4, '0')}`
export const hex6 = (n: number) => `0x${n.toString(16).toUpperCase().padStart(6, '0')}`

export const pad2 = (n: number) => String(n).padStart(2, '0')

export const hexWide = (n: number) => `0x${n.toString(16).toUpperCase()}`

export const sourceLabel = (source: string) =>
  source === 'manual_override' ? 'manual' : source

export function daliVersion(v: number | null): string {
  if (v == null || v === 0) return '—'
  if (v === 0xff) return 'unknown'
  return `${v >> 2}.${v & 3}`
}

let deviceNowMs: number | null = null
let deviceNowSampledAt = 0

export function registerDeviceNow(nowMs: number | undefined): void {
  if (typeof nowMs !== 'number' || nowMs <= 0) return
  deviceNowMs = nowMs
  deviceNowSampledAt = Date.now()
}

export function deviceNow(): number | null {
  if (deviceNowMs == null) return null
  return deviceNowMs + (Date.now() - deviceNowSampledAt)
}

export function ago(epochMs: number | null | undefined): string {
  if (epochMs == null) return 'never'
  const now = deviceNow()
  if (now == null) return '—'
  const d = Math.max(0, now - epochMs)
  if (d < 60_000) return `${Math.floor(d / 1000)} s ago`
  if (d < 3_600_000) return `${Math.floor(d / 60_000)} m ago`
  if (d < 86_400_000) return `${Math.floor(d / 3_600_000)} h ago`
  return `${Math.floor(d / 86_400_000)} d ago`
}

export function bytes(n: number): string {
  if (n < 1024) return `${n} B`
  return `${(n / 1024).toFixed(1)} KB`
}

export function uptime(ms: number): string {
  const s = Math.floor(ms / 1000)
  const d = Math.floor(s / 86400)
  const h = Math.floor((s % 86400) / 3600)
  const m = Math.floor((s % 3600) / 60)
  if (d > 0) return `${d} d ${h} h ${pad2(m)} m`
  if (h > 0) return `${h} h ${pad2(m)} m`
  return `${m} m ${pad2(s % 60)} s`
}

export function typeLabel(
  deviceType: string,
  colorMode: string,
  caps?: CapabilityFlags,
): { label: string; dt8: boolean } {
  if (deviceType === 'dt6_led') return { label: 'DT6 LED', dt8: false }
  if (deviceType === 'dt8_color') {
    const mode =
      colorMode !== 'unknown' && colorMode !== ''
        ? colorMode
        : caps?.rgb
          ? 'rgb'
          : caps?.cct
            ? 'cct'
            : caps?.xy
              ? 'xy'
              : ''
    if (mode === 'cct') return { label: 'DT8 CCT', dt8: true }
    if (mode === 'rgb') return { label: 'DT8 RGB', dt8: true }
    if (mode === 'xy') return { label: 'DT8 XY', dt8: true }
    return { label: 'DT8', dt8: true }
  }
  if (deviceType === 'unknown' || deviceType === '') return { label: 'unknown', dt8: false }
  return { label: deviceType, dt8: false }
}


const CCT_RAMP: [kelvin: number, r: number, g: number, b: number][] = [
  [2000, 255, 147, 41],
  [2700, 255, 180, 107],
  [4000, 255, 214, 170],
  [5000, 255, 241, 224],
  [6500, 202, 218, 255],
]

export function kelvinRgb(kelvin: number): [number, number, number] {
  const k = Math.min(Math.max(kelvin, CCT_RAMP[0][0]), CCT_RAMP[CCT_RAMP.length - 1][0])
  for (let i = 1; i < CCT_RAMP.length; i++) {
    const [k1, r1, g1, b1] = CCT_RAMP[i]
    if (k > k1) continue
    const [k0, r0, g0, b0] = CCT_RAMP[i - 1]
    const t = k1 === k0 ? 0 : (k - k0) / (k1 - k0)
    return [
      Math.round(r0 + (r1 - r0) * t),
      Math.round(g0 + (g1 - g0) * t),
      Math.round(b0 + (b1 - b0) * t),
    ]
  }
  const last = CCT_RAMP[CCT_RAMP.length - 1]
  return [last[1], last[2], last[3]]
}

export function rgbHex(r: number, g: number, b: number): string {
  const h = (v: number) => Math.round(Math.min(255, Math.max(0, v))).toString(16).toUpperCase().padStart(2, '0')
  return `#${h(r)}${h(g)}${h(b)}`
}

export function lampState(
  state: RuntimeState,
  verifying: boolean,
): {
  cls: string
  label: string
  colour?: string
  glow?: string
  qualifier?: string
  title: string
} {
  if (state.error?.code === 'device_absent') {
    const had = state.level != null ? ` · was ${state.level}` : ''
    return {
      cls: 'absent',
      label: 'no answer',
      qualifier: state.level != null ? `was ${state.level}` : undefined,
      title:
        `nothing answered a read addressed to this device${had}. The gear's own supply is ` +
        `the usual cause — a control gear with no mains cannot answer, which is a different ` +
        `fact from lamp failure (that one the driver reports while alive).`,
    }
  }
  if (state.power === 'off') {
    return { cls: 'off', label: 'Off', title: 'off' }
  }
  if (state.power !== 'on') {
    return { cls: 'unknown', label: 'unknown', title: 'never observed since boot' }
  }
  const observed = state.value_source === 'poller'
  const unconfirmed = !observed && !verifying
  const level = state.level
  const lit = level ?? 0
  const alpha = lit <= 0 ? 0.35 : 0.35 + 0.65 * Math.min(1, lit / LEVEL_MAX)
  let rgb: [number, number, number] = [240, 180, 41]
  let qualifier: string | undefined
  if (state.color_mode === 'cct' && state.color_temperature_kelvin != null) {
    rgb = kelvinRgb(state.color_temperature_kelvin)
    qualifier = `${state.color_temperature_kelvin} K`
  } else if ((state.color_mode === 'rgb' || state.color_mode === 'rgbwaf') && state.rgb != null) {
    const { r, g, b } = state.rgb
    const peak = Math.max(r, g, b, 1)
    rgb = [Math.round((r / peak) * 255), Math.round((g / peak) * 255), Math.round((b / peak) * 255)]
    qualifier = rgbHex(r, g, b)
  } else if (state.color_mode === 'xy' && state.xy != null) {
    qualifier = `xy ${state.xy.x.toFixed(3)} ${state.xy.y.toFixed(3)}`
  }
  const [r, g, b] = rgb
  const levelWords = level == null ? 'on, level not read' : `level ${level}`
  return {
    cls: unconfirmed ? 'on unconfirmed' : 'on',
    label: level == null ? 'on' : String(level),
    colour: `rgba(${r}, ${g}, ${b}, ${alpha.toFixed(2)})`,
    glow:
      !unconfirmed && level != null && level > LEVEL_MAX / 2
        ? `0 0 7px rgba(${r}, ${g}, ${b}, 0.45)`
        : undefined,
    qualifier,
    title: unconfirmed
      ? `commanded ${level == null ? 'on' : `to level ${level}`}${qualifier ? ` · ${qualifier}` : ''} — and nothing ` +
        `will check it: polling is off. An arc-power command carries no acknowledgment, so this ` +
        `is what was sent, not what the gear did. Enable the poller to have it read back.`
      : `on at ${levelWords}${qualifier ? ` · ${qualifier}` : ''} · ${state.value_source}`,
  }
}

export function kelvinCss(kelvin: number): string {
  const [r, g, b] = kelvinRgb(kelvin)
  return `rgb(${r}, ${g}, ${b})`
}

export function busHealth(
  wire: DaliWireCounters,
  opts: { enabled: boolean },
): { cls: string; label: string; detail: string } {
  if (!opts.enabled) {
    return {
      cls: 'idle',
      label: 'Disabled',
      detail: 'the adapter is switched off — commands are refused at the gate, nothing reaches the wire',
    }
  }
  if (wire.system_failure_active > 0) {
    return {
      cls: 'err',
      label: 'System failure',
      detail: 'the line has been held active for over 550 ms (IEC 62386-101 §4.11) — a short across the pair, or the supply is gone. No gear can be reached.',
    }
  }
  if (wire.bus_power_down_active > 0) {
    return {
      cls: 'err',
      label: 'No bus power',
      detail: 'the line has been held active for over 45 ms — bus power down. Check the DALI supply and the wiring before reading anything else on this page.',
    }
  }
  const episodes = wire.bus_power_down_entries + wire.system_failure_entries
  if (episodes > 0) {
    return {
      cls: 'warn',
      label: 'Recovered',
      detail: `the bus is up now, but it went down ${episodes} time${episodes === 1 ? '' : 's'} since boot — intermittent supply or wiring.`,
    }
  }
  const frames = wire.frames_sent_by_priority.reduce((a, b) => a + b, 0)
  if (frames === 0) {
    return {
      cls: 'idle',
      label: 'Not observed',
      detail: 'no frame has gone out since boot, so the PHY has classified nothing yet. Run a scan or set a level.',
    }
  }
  if (wire.bus_acquire_timeout > 0 || wire.retry_exhausted > 0) {
    return {
      cls: 'warn',
      label: 'Contended',
      detail: `${wire.bus_acquire_timeout} frame${wire.bus_acquire_timeout === 1 ? '' : 's'} could not take the bus and ${wire.retry_exhausted} gave up after retrying — another master, or a marginal signal.`,
    }
  }
  return {
    cls: 'ok',
    label: 'Healthy',
    detail: `${frames} frames sent, no power-down or system-failure condition seen since boot.`,
  }
}

export const STATUS_FLAG_LABELS: [key: string, label: string, cls: string, faulty: boolean][] = [
  ['lamp_failure', 'Lamp failure', 'err', true],
  ['gear_failure', 'Gear failure', 'err', true],
  ['lamp_on', 'Lamp lit', 'info', false],
  ['limit_error', 'Limit error', 'warn', true],
  ['fade_running', 'Fade running', 'info', false],
  ['reset_state', 'Reset state', 'warn', true],
  ['missing_short_address', 'No short address', 'warn', true],
  ['power_cycle_seen', 'Power cycle seen', 'warn', true],
]

export function statusSummary(state: RuntimeState): { cls: string; label: string } | null {
  if (state.error?.code === 'device_absent') return null
  const st = state.status
  if (!st) return null
  for (const [key, label, cls, faulty] of STATUS_FLAG_LABELS) {
    if (faulty && (st as unknown as Record<string, boolean>)[key]) return { cls, label }
  }
  return { cls: 'ok-txt', label: 'OK' }
}

const LIGHT_SOURCE_TYPES: Record<number, string> = {
  0: 'Fluorescent',
  2: 'HID',
  3: 'LV halogen',
  4: 'Incandescent',
  6: 'LED',
  7: 'OLED',
  252: 'Other',
  253: 'Unknown / converter',
  254: 'No light source',
}

function lightSourceName(code: number): string {
  return LIGHT_SOURCE_TYPES[code] ?? `Reserved (${code})`
}

export function lightSourceType(code: number | null, packed: number | null): string | null {
  if (code == null) return null
  if (code !== 0xff) return lightSourceName(code)
  if (packed == null) return 'Multiple'
  const slots = [(packed >> 16) & 0xff, (packed >> 8) & 0xff, packed & 0xff]
  const named = slots.filter((c, i) => !(i > 0 && (c === 254 || c === 255))).map(lightSourceName)
  return slots[2] === 255 ? `${named.join(' · ')} · …` : named.join(' · ')
}

export function attrOf(
  attributes: Attributes,
  section: string,
  field: string,
): ObservedValue<unknown> | undefined {
  return attributes[section]?.[field]
}

export function attrNum(attributes: Attributes, section: string, field: string): number | null {
  const v = attrOf(attributes, section, field)?.value
  return typeof v === 'number' ? v : null
}

export function memoryEnergyOf(attributes: Attributes): MemoryEnergy | undefined {
  return (attributes as unknown as { memory_energy?: MemoryEnergy }).memory_energy
}

export function memoryDiagnosticsOf(attributes: Attributes): MemoryDiagnostics | undefined {
  return (attributes as unknown as { memory_diagnostics?: MemoryDiagnostics }).memory_diagnostics
}

export function memoryBusUnitOf(attributes: Attributes): MemoryBusUnit | undefined {
  return (attributes as unknown as { memory_bus_unit?: MemoryBusUnit }).memory_bus_unit
}

export function memoryLuminaireOf(attributes: Attributes): MemoryLuminaire | undefined {
  return (attributes as unknown as { memory_luminaire?: MemoryLuminaire }).memory_luminaire
}

export function lightDistributionLabel(raw: number): string | null {
  const ies = ['not specified', 'Type I', 'Type II', 'Type III', 'Type IV', 'Type V', 'Type VS']
  if (raw < ies.length) return ies[raw]
  if (raw === 253) return 'emergency luminaire'
  if (raw === 254) return 'other'
  return null
}

export const TMASK_FAULT_AFTER_MS = 30_000

export const BANK_TEMPERATURE_OFFSET = 60

export type BankRender =
  | { kind: 'value'; text: string; saturated: boolean }
  | { kind: 'not_implemented' }
  | { kind: 'tmask'; stale: boolean }
  | { kind: 'unread' }

export function renderBank(
  ov: ObservedValue<BankReading> | undefined,
  now: number,
  format: (raw: number) => string,
): BankRender {
  const r = ov?.value
  if (!r) return { kind: 'unread' }
  if (r.not_implemented) return { kind: 'not_implemented' }
  if (r.temporarily_unavailable) {
    const since = r.tmask_since_ms ?? null
    return { kind: 'tmask', stale: since != null && now - since > TMASK_FAULT_AFTER_MS }
  }
  if (r.value == null) return { kind: 'unread' }
  return { kind: 'value', text: format(r.value), saturated: r.saturated }
}

export function scaleLabel(exp: number | null | undefined, unit: string): string {
  return exp == null ? unit : `x10^${exp} ${unit}`
}


export function isPreempted(
  op?: { status?: string; error?: { code?: string } } | null,
): boolean {
  return op?.status === 'failed' && op?.error?.code === 'preempted'
}

export function opStatusLabel(op: { status: string; error?: { code?: string } }): string {
  return isPreempted(op) ? 'interrupted' : op.status.replace('_', ' ')
}

export function opStatusChip(
  status: string,
  errorCode?: string,
): { cls: string; spin: boolean } {
  if (status === 'failed' && errorCode === 'preempted') return { cls: 'stood-down', spin: false }
  switch (status) {
    case 'succeeded':
      return { cls: 'ok', spin: false }
    case 'failed':
      return { cls: 'err', spin: false }
    case 'timed_out':
      return { cls: 'warn', spin: false }
    case 'running':
      return { cls: 'run', spin: true }
    case 'accepted':
      return { cls: 'idle', spin: false }
    default:
      return { cls: 'idle', spin: false }
  }
}

export function opTitle(op: Pick<Operation, 'operation_id' | 'type'>): string {
  switch (op.type) {
    case 'discovery':
      return 'Discovery'
    case 'group_apply':
      return 'Group apply'
    case 'scene_apply':
      return 'Scene apply'
    case 'attribute_read':
      return 'Attribute read'
    case 'attribute_write':
      return 'Attribute write'
    case 'memory_bank_read':
      return 'Memory bank read'
    case 'policy_apply':
      return 'Policy apply'
    case 'room_fade':
      return 'Fade of a room'
    default:
      return op.type || op.operation_id
  }
}

const VERIFY_HINTS: Record<string, string> = {
  verify_failed: 'the gear read back another value, so the write did not take — check the device',
  verify_unanswered: 'the gear did not answer the read-back, so the write is unconfirmed — check the device',
  verify_contended: 'several gear answered the read-back — look for a duplicate address',
  read_contended: 'several gear answered the read — look for a duplicate address; nothing was written',
}

const SUBJECT_SENTENCES: Record<string, string> = {
  bank1_lock_not_restored:
    'the bank 1 lock byte did not read back as the write found it, and the fields may be held — read bank 1',
  button_events_not_set_up: 'the settings are in force on the button, but not every key got event scheme 2 — set up events',
  button_settings_result_unknown: 'the button did not say whether it took the settings — save again',
  button_still_answers: 'the button at this address still answers — nothing was changed on the new one',
  adapter_disabled: 'the adapter is off',
  controller_passive: 'this controller is passive, another one has the line',
  controller_quiescent: 'another controller has asked for silence on the line — try again later',
  no_extended_fade_time: 'the device has no extended fade time — choose a fade time instead',
  no_free_short_address: 'every short address is taken, so a device stayed without one — forget the devices that are gone, then try again',
  no_controllers_group: 'the button is in no group of controllers yet, so it would act together with this one — the controller picks one when the button answers its next check, then save again',
  unaddressed_device_not_reached: 'a device without an address is on the line, but the search did not reach it — try again',
  unaddressed_gear_not_reached: 'a gear without an address is on the line, but the search did not reach it — try again',
  outcome_timeout: 'a device did not finish in time — look at its values, then try again',
  room_unknown: 'the room was deleted meanwhile, so nothing was written',
  replacement_not_a_button: 'the new device does not say it is a DB4B button',
  replacement_not_stored: 'the controller could not write down what goes where, so nothing was changed — try again',
  replacement_not_recorded: 'the replacement was called off before the new button moved — start it again',
  key_save_in_progress: 'the previous save of this gesture is still going — wait for it, then save again',
  key_save_dropped: 'the button was removed, reset or got another port mode while it was being saved — nothing is kept',
  button_acts_itself: 'the button acts itself and sends no events, so the controller has nothing to act on — choose another mode on its Settings first',
  no_own_action: 'a button that always acts itself needs at least one command of its own — give a key one, or choose another mode on its Settings',
  settings_changed: 'the button was changed meanwhile, with a phone or by another controller, so nothing was saved — look at it again',
  settings_not_read: 'the settings of the old button were never read, so there is nothing to carry over',
  button_reset_unproved: 'the button does not say that its factory settings are in force — reset again',
  button_replaced: 'another button answers at this address — its settings were not taken for the old one',
  button_record_in_change: 'a phone or another controller is changing the settings of the button right now — read again in a moment',
  memory_bank_pointer_unconfirmed: 'no answer — check that it has power and is on the line, then read again',
  memory_bank_location_unanswered: 'it stopped answering halfway — read again',
  memory_bank_latch_lost: 'the reading was cut off halfway — read again',
  memory_bank_read_misaligned: 'somebody else was reading from it at the same time — read again',
  button_record_unknown: 'the settings of the button have a format this controller does not know',
  button_statistics_unknown: 'the counters of the button have a format this controller does not know',
  bank1_readback: 'the writes went out, but the read-back of bank 1 did not finish, so none is proved — read bank 1',
}

function serverMessage(error: { code: string; message?: string }): string | null {
  return error.message && error.message !== error.code ? error.message : null
}

export function opFailureDetail(op: Pick<Operation, 'status' | 'error'>): string | null {
  const error = op.error
  if (!error || isPreempted(op)) return null
  const message = serverMessage(error)
  if (message) return SUBJECT_SENTENCES[message] ?? message
  return VERIFY_HINTS[error.code] ?? null
}

export function opFailure(op: Pick<Operation, 'status' | 'error'>): string | null {
  const error = op.error
  if (!error || isPreempted(op)) return null
  const detail = opFailureDetail(op)
  if (detail && !serverMessage(error)) return detail
  return detail ? `${error.code} — ${detail}` : error.code
}

const OVER = new Set(['succeeded', 'failed', 'timed_out', 'cancelled'])

export const isOver = ({ status }: Pick<Operation, 'status'>) => OVER.has(status)

export type OpEnd = 'succeeded' | 'failed' | 'not_known'

export function opEnd(op: Pick<Operation, 'status'> | null): OpEnd {
  if (op?.status === 'succeeded') return 'succeeded'
  return op?.status === 'failed' ? 'failed' : 'not_known'
}

export const PREEMPTED_DETAIL = 'Stood down for an operator command'

export function opNotDone(op: Pick<Operation, 'status' | 'error'>): string | null {
  if (op.status === 'succeeded') return null
  if (isPreempted(op)) return 'the line is busy with commands — read again in a moment'
  return opFailureDetail(op) ?? op.error?.code ?? opStatusLabel(op)
}

const READ_ONLY_TYPES = new Set(['attribute_read', 'memory_bank_read'])

export function preemptedNote(op: Pick<Operation, 'type'>): string {
  return READ_ONLY_TYPES.has(op.type)
    ? `${PREEMPTED_DETAIL} — nothing was changed.`
    : `${PREEMPTED_DETAIL}; whatever it did before that is not undone.`
}

const HTTP_CLIENT_ERROR = 400
const HTTP_SERVER_ERROR = 500

export function startRefused(status: number | undefined, retried: boolean): boolean {
  return !retried && status !== undefined && status >= HTTP_CLIENT_ERROR && status < HTTP_SERVER_ERROR
}

export function notKnownToast(reason: string): { status: string; detail: string } {
  return { status: 'unknown', detail: `status not known — ${reason}` }
}

export function startFailureToast(
  failure: { status?: number; text: string },
  retried: boolean,
): { status: string; detail: string } {
  return startRefused(failure.status, retried) ? { status: 'failed', detail: failure.text } : notKnownToast(failure.text)
}

export function opSummary(op: Operation): string | null {
  const r = op.result
  if (!r) return null
  const parts: string[] = []
  if (r.programmed_total != null) parts.push(`${r.programmed_total} programmed`)
  if (r.written_total != null) parts.push(`${r.written_total} written`)
  if (r.updated_total != null && r.updated_total > 0) parts.push(`${r.updated_total} updated`)
  if (r.cleared_total != null && r.cleared_total > 0) parts.push(`${r.cleared_total} cleared`)
  if (r.skipped_total != null && r.skipped_total > 0) parts.push(`${r.skipped_total} skipped`)
  if (r.failed_total != null && r.failed_total > 0) parts.push(`${r.failed_total} failed`)
  if (r.entities_published != null) parts.push(`${r.entities_published} announced`)
  if (r.entities_failed != null && r.entities_failed > 0) {
    parts.push(`${r.entities_failed} refused`)
  }
  return parts.length > 0 ? parts.join(' · ') : null
}

export const DEVICE_CLOCK_FLOOR_MS = 1_704_067_200_000

export function deviceClock(ms: number): { text: string; anchored: boolean } {
  if (ms >= DEVICE_CLOCK_FLOOR_MS) {
    const d = new Date(ms)
    return {
      text: `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`
        + `.${String(d.getMilliseconds()).padStart(3, '0')}`,
      anchored: true,
    }
  }
  return { text: sinceBoot(ms), anchored: false }
}

function sinceBoot(ms: number): string {
  const total = Math.max(0, Math.floor(ms))
  const millis = String(total % 1000).padStart(3, '0')
  const s = Math.floor(total / 1000)
  if (s < 60) return `+${s}.${millis}`
  if (s < 3600) return `+${Math.floor(s / 60)}:${pad2(s % 60)}.${millis}`
  return `+${Math.floor(s / 3600)}:${pad2(Math.floor((s % 3600) / 60))}:${pad2(s % 60)}.${millis}`
}

export const UNANCHORED_CLOCK_HINT =
  'time since boot: the controller had not synced its clock (SNTP) when this was recorded'

export function timestamp(): string {
  const d = new Date()
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}.${String(d.getMilliseconds()).padStart(3, '0')}`
}

const RGBWAF_CONTROL_TYPE_MASK = 0xc0
const RGBWAF_CONTROL_209_CHANNEL = 0x00
const RGBWAF_CONTROL_209_COLOUR = 0x40
const RGBWAF_CONTROL_NORMALISED = 0x80
const RGBWAF_CONTROL_EXTENDED = 0xc0
const RGBWAF_CONTROL_TYPE_LABELS: Record<number, string> = {
  [RGBWAF_CONTROL_209_CHANNEL]: 'reserved (209:2011 channel control)',
  [RGBWAF_CONTROL_209_COLOUR]: 'reserved (209:2011 colour control)',
  [RGBWAF_CONTROL_NORMALISED]: 'normalised colour control',
  [RGBWAF_CONTROL_EXTENDED]: 'extended colour control',
}

export const rgbwafControlType = (b: number): string =>
  RGBWAF_CONTROL_TYPE_LABELS[b & RGBWAF_CONTROL_TYPE_MASK]

export const rgbwafDrives = (b: number): boolean => (b & 0x3f) === 0

export const rgbwafIsTarget = (b: number): boolean =>
  (b & RGBWAF_CONTROL_TYPE_MASK) === RGBWAF_CONTROL_NORMALISED && rgbwafDrives(b)

const RGBWAF_CHANNELS = ['R', 'G', 'B', 'W', 'A', 'F']

export const rgbwafChannelNames = (linked: number): string =>
  RGBWAF_CHANNELS.filter((_, i) => linked & (1 << i)).join(' ')

const REFUSAL_TEXTS: Record<string, string> = {
  controller_standby:
    'This controller is the standby and copies its settings from the other one, so the change would be lost. Make it on the controller that is driving the bus.',
  room_fade_running: 'The fade of this room is already being written. Wait for it to end.',
  room_has_no_light: 'This room has no light that comes on yet. Add one on the page of the room first.',
  'room.room_id': 'There is no such room any more.',
  'master.master_id': 'There is no such master switch any more.',
  button_acts_itself: 'This button always acts by itself and takes no commands of the controller. Its settings can change that.',
  settings_not_read: 'The settings of this button were not read yet. Open its page and wait for them.',
  redundancy_peer: 'This is the other controller of the pair, not a button.',
  key_of_another_node: 'This key belongs to another controller of the cluster.',
  key_save_in_progress: 'The previous save of this gesture is still going. Try again in a moment.',
  key_saves_busy: 'Other keys are being saved. Try again in a moment.',
  key_actions_full: 'The controller holds no more key actions. Remove one first.',
}

export function refusalText(status: number, code: string, message: string): string {
  const known = REFUSAL_TEXTS[code] ?? REFUSAL_TEXTS[message]
  if (known) return known
  return message && message !== code ? `${status} ${code} — ${message}` : `${status} ${code}`
}

const RULE_SET_CONFLICT = 'rule_set_conflict'

export function isRuleSetConflict(code: string | undefined, message: string | undefined): boolean {
  return code === RULE_SET_CONFLICT || message === RULE_SET_CONFLICT
}
