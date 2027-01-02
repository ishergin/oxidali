import { notTaken, type NumberRange, type Typed } from '../typed.js'

const MOST_GROUP = 31
const MS_PER_UNIT = 20
const LEAST_WINDOW = 5
const MOST_WINDOW = 100
const MOST_UNITS = 255
const LEAST_STUCK_S = 5

export const EVENT_SCHEMES: NumberRange = { min: 0, max: 4 }
export const EVENT_PRIORITIES: NumberRange = { min: 3, max: 5 }

interface InstanceTimer {
  field: string
  unit: number
  unitName: string
  least: number
  most: number
  mayBeOff?: boolean
}

export const INSTANCE_TIMERS: readonly InstanceTimer[] = [
  { field: 't_short_ms', unit: MS_PER_UNIT, unitName: 'ms', least: 1, most: MOST_UNITS },
  { field: 't_double_ms', unit: MS_PER_UNIT, unitName: 'ms', least: LEAST_WINDOW, most: MOST_WINDOW, mayBeOff: true },
  { field: 't_repeat_ms', unit: MS_PER_UNIT, unitName: 'ms', least: LEAST_WINDOW, most: MOST_WINDOW },
  { field: 't_stuck_s', unit: 1, unitName: 's', least: LEAST_STUCK_S, most: MOST_UNITS },
]
const NO_GROUP = ['', '—']

export type GroupSlots = readonly (number | null)[]

export function withEventToggled(filter: readonly number[], bit: number): number[] {
  const [low = 0, ...rest] = filter
  return [low ^ (1 << bit), ...rest]
}

export function typedGroup(raw: string): Typed<number | null> {
  const text = raw.trim()
  if (NO_GROUP.includes(text)) return { value: null }
  const group = Number(text)
  return Number.isInteger(group) && group >= 0 && group <= MOST_GROUP ? { value: group } : notTaken(raw, `0 to ${MOST_GROUP}`)
}

export function typedTimer(raw: string, { unit, least, most, mayBeOff = false }: InstanceTimer): Typed<number> {
  const text = raw.trim()
  const value = text === '' ? Number.NaN : Number(text)
  const isTaken = (mayBeOff && value === 0) || (value % unit === 0 && value >= least * unit && value <= most * unit)
  const steps = unit > 1 ? ` in steps of ${unit}` : ''
  return isTaken ? { value } : notTaken(raw, `${mayBeOff ? '0 for off, or ' : ''}${least * unit} to ${most * unit}${steps}`)
}

export const withGroupIn = (groups: GroupSlots, slot: number, group: number | null): GroupSlots =>
  groups.map((held, at) => (at === slot ? group : held))
