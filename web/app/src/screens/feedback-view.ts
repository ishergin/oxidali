const DUTY_MASK = 0b111
const PERIOD_SHIFT = 3
const PERIOD_MASK = 0b111
const CYCLES_SHIFT = 6
const CYCLES_MASK = 0b11
const EIGHTHS = 8
const HALF_SECOND = 0.5
const STEADY_DUTY = 7
const ENDLESS = 3

export const TIMING_FIELDS = ['period', 'duty', 'cycles'] as const

export type TimingField = (typeof TIMING_FIELDS)[number]

export interface FeedbackTiming {
  duty: number
  period: number
  cycles: number
}

function steps(mask: number): number[] {
  return Array.from({ length: mask + 1 }, (_, i) => i)
}

export function timingOptions(field: TimingField): [number, string][] {
  if (field === 'cycles') return steps(CYCLES_MASK).map((v) => [v, cyclesText(v)])
  if (field === 'period') return steps(PERIOD_MASK).map((v) => [v, periodText(v)])
  return steps(DUTY_MASK).map((v) => [v, dutyText(v)])
}

export function decodeTiming(byte: number): FeedbackTiming {
  return {
    duty: byte & DUTY_MASK,
    period: (byte >> PERIOD_SHIFT) & PERIOD_MASK,
    cycles: (byte >> CYCLES_SHIFT) & CYCLES_MASK,
  }
}

export function encodeTiming(timing: FeedbackTiming): number {
  return (
    (timing.duty & DUTY_MASK) |
    ((timing.period & PERIOD_MASK) << PERIOD_SHIFT) |
    ((timing.cycles & CYCLES_MASK) << CYCLES_SHIFT)
  )
}

export function periodText(period: number): string {
  return `${((period + 1) * HALF_SECOND).toFixed(1)} s`
}

export function dutyText(duty: number): string {
  return `${duty + 1}/${EIGHTHS}`
}

export function cyclesText(cycles: number): string {
  if (cycles === ENDLESS) return 'endless'
  return cycles === 0 ? 'one cycle' : `${cycles + 1} cycles`
}

export function steady(timing: FeedbackTiming): boolean {
  return timing.duty === STEADY_DUTY && timing.cycles === ENDLESS
}

export function timingText(byte: number): string {
  const timing = decodeTiming(byte)
  if (steady(timing)) return 'steady'
  return `${periodText(timing.period)} · ${dutyText(timing.duty)} · ${cyclesText(timing.cycles)}`
}

export type ColourChannel = 'r' | 'g' | 'b'

const CHANNEL_SHIFT: Record<ColourChannel, number> = { r: 0, g: 2, b: 4 }
const CHANNEL_MASK = 0b11
const FULL = 255
const CHANNEL_INITIALS: Record<ColourChannel, string> = { r: 'R', g: 'G', b: 'B' }

export const CHANNELS: readonly ColourChannel[] = ['r', 'g', 'b']
export const CHANNEL_LEVELS: readonly number[] = steps(CHANNEL_MASK)
export const COLOUR_MIN = 1
export const COLOUR_MAX = 63

export function channelLabel(channel: ColourChannel, level: number): string {
  return `${CHANNEL_INITIALS[channel]}${level}`
}

export function colourChannel(colour: number, channel: ColourChannel): number {
  return (colour >> CHANNEL_SHIFT[channel]) & CHANNEL_MASK
}

export function withColourChannel(colour: number, channel: ColourChannel, value: number): number {
  const shift = CHANNEL_SHIFT[channel]
  return ((colour & ~(CHANNEL_MASK << shift)) | ((value & CHANNEL_MASK) << shift)) & COLOUR_MAX
}

export function colourCss(colour: number | null): string {
  if (colour === null || (colour & COLOUR_MAX) < COLOUR_MIN) return 'transparent'
  const channels = CHANNELS.map((c) => colourChannel(colour, c))
  const max = Math.max(...channels)
  const lit = channels.map((v) => Math.round((v / max) * FULL))
  return `rgb(${lit[0]}, ${lit[1]}, ${lit[2]})`
}

const EMPTY_BYTE = 0

export type Picks<F extends string> = Partial<Record<F, number>>

export function allPicked<F extends string>(fields: readonly F[], picks: Picks<F>): boolean {
  return fields.every((field) => picks[field] !== undefined)
}

export function withPicks<F extends string>(
  picks: Picks<F>,
  write: (byte: number, field: F, value: number) => number,
): number {
  return (Object.keys(picks) as F[]).reduce(
    (byte, field) => write(byte, field, picks[field] ?? EMPTY_BYTE),
    EMPTY_BYTE,
  )
}

export function withoutPick<F extends string>(picks: Picks<F>, field: F): Picks<F> {
  const rest = { ...picks }
  delete rest[field]
  return rest
}
