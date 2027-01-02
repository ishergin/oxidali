import { LEVEL_MAX } from './format.js'

const TIME = /^\d{2}:\d{2}$/

export const typedTime = (raw: string): string | null => (TIME.test(raw) ? raw : null)

export interface NumberRange {
  min: number
  max: number
}

export const LEVELS: NumberRange = { min: 0, max: LEVEL_MAX }
export const SHORT_ADDRESSES: NumberRange = { min: 0, max: 63 }

export type Typed<T> = { value: T } | { refusal: string }

export function typedNumber(raw: string, { min, max }: NumberRange): Typed<number> {
  const text = raw.trim()
  if (text === '') return { refusal: `a number is needed: ${min} to ${max}` }
  const value = Math.round(Number(text))
  return value >= min && value <= max ? { value } : { refusal: `${text} is not taken: ${min} to ${max}` }
}

export const typedOptional = (raw: string, range: NumberRange): Typed<number | null> =>
  raw.trim() === '' ? { value: null } : typedNumber(raw, range)
