import { LEVEL_MAX } from './format.js'

const TIME = /^\d{2}:\d{2}$/
const WHOLE = /^[+−-]?\d+$/

export const typedTime = (raw: string): string | null => (TIME.test(raw) ? raw : null)

export interface NumberRange {
  min: number
  max: number
}

export const LEVELS: NumberRange = { min: 0, max: LEVEL_MAX }
export const SHORT_ADDRESSES: NumberRange = { min: 0, max: 63 }
export const BYTES: NumberRange = { min: 0, max: 255 }
export const KELVINS: NumberRange = { min: 1000, max: 20_000 }
export const PORTS: NumberRange = { min: 1, max: 65_535 }
export const SHARES: NumberRange = { min: 0, max: 1 }

export type Keypad = 'numeric' | 'decimal' | 'text'

export const keypadFor = ({ min }: NumberRange, unsigned: Keypad = 'numeric'): Keypad => (min < 0 ? 'text' : unsigned)

export type Typed<T> = { value: T } | { refusal: string }

export function notTaken(raw: string, takes: string): { refusal: string } {
  const text = raw.trim()
  return { refusal: text === '' ? `a number is needed: ${takes}` : `${text} is not taken: ${takes}` }
}

export const numberOf = (raw: string) => (raw.trim() === '' ? Number.NaN : Number(raw.trim().replace(',', '.').replace('−', '-')))

const within = (raw: string, value: number, { min, max }: NumberRange): Typed<number> =>
  value >= min && value <= max ? { value } : notTaken(raw, `${min} to ${max}`)

export function typedNumber(raw: string, range: NumberRange): Typed<number> {
  const value = numberOf(raw)
  const isFraction = Number.isFinite(value) && !WHOLE.test(raw.trim())
  return isFraction ? notTaken(raw, `a whole number, ${range.min} to ${range.max}`) : within(raw, value, range)
}

export const typedDecimal = (raw: string, range: NumberRange) => within(raw, numberOf(raw), range)

export const typedOptional = (raw: string, range: NumberRange): Typed<number | null> =>
  raw.trim() === '' ? { value: null } : typedNumber(raw, range)
