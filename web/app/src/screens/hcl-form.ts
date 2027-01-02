import type { HclLocation, HclSchedule, HclSchedulePoint, HclTarget, HclTimeRef } from '../api/types.js'
import { clampInt } from '../format.js'
import { MINUTES_PER_DAY, timeText } from './hcl-when.js'

const COOLEST_K = 20_000
const WARMEST_K = 1_000
const MOST_SUN_OFFSET = 720
const MOST_LATITUDE = 90
const MOST_LONGITUDE = 180
const NOON = 720
const CLOCK_STEP = 60
const SUN_STEP = 30
const NEW_POINT = { level_mode: 'absolute', level: 128, color_temperature_kelvin: 3000 } as const

export const NEEDS_LOCATION = 'Required: a sunrise/sunset point cannot be placed without one.'

export interface Coordinates {
  latitude: string
  longitude: string
}

export interface ScheduleForm extends Omit<HclSchedule, 'location'> {
  coordinates: Coordinates
}

const coordinatesOf = (location: HclLocation | null): Coordinates => ({
  latitude: location ? String(location.latitude_deg) : '',
  longitude: location ? String(location.longitude_deg) : '',
})

export function formOf({ location, ...rest }: HclSchedule): ScheduleForm {
  return { ...rest, coordinates: coordinatesOf(location) }
}

export function schedulePatch({ coordinates, ...rest }: Partial<ScheduleForm>): Partial<HclSchedule> {
  return coordinates ? { ...rest, location: locationOf(coordinates) } : rest
}

const isSet = (typed: string) => typed !== ''

function locationOf({ latitude, longitude }: Coordinates): HclLocation | null {
  return isSet(latitude) && isSet(longitude) ? { latitude_deg: Number(latitude), longitude_deg: Number(longitude) } : null
}

export function typedCoordinate(raw: string): string {
  const text = raw.trim().replace(',', '.')
  return text === '' || !Number.isFinite(Number(text)) ? raw.trim() : String(Number(text))
}

const isWithin = (typed: string, most: number) => Number.isFinite(Number(typed)) && Math.abs(Number(typed)) <= most

function locationProblem({ latitude, longitude }: Coordinates, points: readonly HclSchedulePoint[]): string | null {
  const given = [latitude, longitude].filter(isSet).length
  if (given === 1) return 'A location is both a latitude and a longitude.'
  if (!isWithin(latitude, MOST_LATITUDE)) return 'A latitude is a number of degrees from −90 to 90.'
  if (!isWithin(longitude, MOST_LONGITUDE)) return 'A longitude is a number of degrees from −180 to 180.'
  const needsLocation = given === 0 && points.some((p) => p.time_ref !== 'absolute')
  return needsLocation ? NEEDS_LOCATION : null
}

const isSameTime = (a: HclSchedulePoint, b: HclSchedulePoint) =>
  a.time_ref === b.time_ref && a.offset_minutes === b.offset_minutes

function pointsProblem(points: readonly HclSchedulePoint[]): string | null {
  const twice = points.find((point, at) => points.slice(0, at).some((other) => isSameTime(point, other)))
  return twice ? `Two points are at ${timeText(twice)}: one time has one point.` : null
}

const isEmptyGroup = ({ scope, group_ids }: HclTarget) => scope === 'group' && (group_ids ?? []).length === 0

export interface FormProblems {
  points: string | null
  targets: string | null
  days: string | null
  location: string | null
}

export function problemsOf({ points, targets, active_days, coordinates }: ScheduleForm): FormProblems {
  return {
    points: pointsProblem(points),
    targets: targets.some(isEmptyGroup) ? 'A target of groups names at least one group.' : null,
    days: active_days.length === 0 ? 'A schedule runs on at least one day.' : null,
    location: locationProblem(coordinates, points),
  }
}

export const firstProblem = ({ points, targets, days, location }: FormProblems) => points ?? targets ?? days ?? location

const CLOCK_SLOTS = { first: NOON, step: CLOCK_STEP, span: MINUTES_PER_DAY }
const SUN_SLOTS = { first: 0, step: SUN_STEP, span: MOST_SUN_OFFSET + SUN_STEP }

function freeOffset(points: readonly HclSchedulePoint[], time_ref: HclTimeRef): number {
  const { first, step, span } = time_ref === 'absolute' ? CLOCK_SLOTS : SUN_SLOTS
  const taken = new Set(points.filter((p) => p.time_ref === time_ref).map((p) => p.offset_minutes))
  const slots = Array.from({ length: span / step }, (_, at) => (first + at * step) % span)
  return slots.find((slot) => !taken.has(slot)) ?? first
}

export function withPoint(points: readonly HclSchedulePoint[]): HclSchedulePoint[] {
  return [...points, { ...NEW_POINT, time_ref: 'absolute', offset_minutes: freeOffset(points, 'absolute') }]
}

export function withTimeRef(points: readonly HclSchedulePoint[], index: number, time_ref: HclTimeRef): HclSchedulePoint[] {
  const point = points[index]
  const isSameClock = (point.time_ref === 'absolute') === (time_ref === 'absolute')
  const offset_minutes = isSameClock ? point.offset_minutes : freeOffset(points, time_ref)
  return points.map((held, at) => (at === index ? { ...held, time_ref, offset_minutes } : held))
}

export const typedSunOffset = (raw: string, held: number) =>
  clampInt(raw.trim().replace('−', '-'), -MOST_SUN_OFFSET, MOST_SUN_OFFSET, held)

export function typedKelvin(raw: string, held: number | null): number | null {
  if (raw.trim() === '') return null
  const typed = clampInt(raw, WARMEST_K, COOLEST_K, Number.NaN)
  return Number.isNaN(typed) ? held : typed
}
