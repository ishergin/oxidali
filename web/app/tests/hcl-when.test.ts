import assert from 'node:assert/strict'
import test from 'node:test'

import type { HclSchedulePoint, HclTimeRef, Weekday } from '../src/api/types.js'
import { describePoint, hhmm, localNow, minutesAt, nextPointText, WEEKDAYS } from '../src/screens/hcl-when.js'

const point = (offset_minutes: number, time_ref: HclTimeRef = 'absolute'): HclSchedulePoint => ({
  time_ref,
  offset_minutes,
  level_mode: 'absolute',
  level: 100,
  color_temperature_kelvin: null,
})
const MONDAY = 0
const FRIDAY = 4
const at = (hours: number, weekday = MONDAY) => ({ minutes: hours * 60, weekday })
const next = (points: HclSchedulePoint[], now: ReturnType<typeof at> | null, active_days: Weekday[] = WEEKDAYS) =>
  nextPointText({ points, active_days }, now)

test('the next point is the earliest one later today, whatever the order they were added in', () => {
  const points = [point(8 * 60), point(20 * 60), point(12 * 60)]
  assert.equal(next(points, at(10)), '12:00 · 100')
  assert.equal(next(points, at(12)), '20:00 · 100')
})

test('after the last point of the day comes the earliest one of the next day the schedule runs', () => {
  const points = [point(20 * 60), point(8 * 60)]
  assert.equal(next(points, at(21)), 'Tu 08:00 · 100')
  assert.equal(next(points, at(21, FRIDAY), ['mon', 'fri']), 'Mo 08:00 · 100')
  assert.equal(next(points, at(10, FRIDAY), ['mon']), 'Mo 08:00 · 100')
  assert.equal(next([point(8 * 60)], at(10), ['mon']), 'Mo 08:00 · 100')
})

test('a point of the sun is named, since the browser does not know when it comes', () => {
  assert.equal(next([point(20 * 60), point(-30, 'sunset')], at(10)), '20:00 · 100, or sunset −30 if earlier')
  assert.equal(next([point(-30, 'sunset')], at(10)), 'sunset −30 · 100')
  assert.equal(next([point(0, 'sunrise'), point(-30, 'sunset')], at(10)), 'sunrise +0 or sunset −30')
  assert.equal(next([point(-30, 'sunset')], at(10), ['wed']), 'We sunset −30 · 100')
})

test('a point of the sun that may be over today names the next day the schedule runs, unless it is tomorrow', () => {
  const sunset = [point(-30, 'sunset')]
  assert.equal(next(sunset, at(23), ['mon', 'fri']), 'today or Fr sunset −30 · 100')
  assert.equal(next(sunset, at(23), ['mon']), 'today or Mo sunset −30 · 100')
  assert.equal(next(sunset, at(23), ['mon', 'tue']), 'sunset −30 · 100')
})

test('without a clock no point is the next one', () => {
  assert.equal(next([point(8 * 60)], null), null)
  assert.equal(next([], at(10)), null)
})

test('the local day is the one of the zone, not of Greenwich', () => {
  const sunday = Date.UTC(2027, 0, 3, 22, 30)
  const clock = { synced: true, unix_ms: sunday, utc_offset_minutes: 180 }
  assert.deepEqual(localNow(clock), { minutes: 90, weekday: MONDAY })
  assert.deepEqual(localNow({ ...clock, utc_offset_minutes: 0 }), { minutes: 22 * 60 + 30, weekday: 6 })
  assert.equal(localNow({ ...clock, synced: false }), null)
  assert.equal(localNow({ ...clock, unix_ms: null }), null)
})

test('a point says its time, its level and its colour', () => {
  assert.equal(describePoint({ ...point(480), color_temperature_kelvin: 3000 }), '08:00 · 100 · 3000 K')
  assert.equal(describePoint({ ...point(480), level_mode: 'last_active', level: null }), '08:00 · last active')
})

test('a time of the clock field is the minute of the day it stands for', () => {
  assert.equal(minutesAt('00:00'), 0)
  assert.equal(minutesAt('23:59'), 1439)
  assert.equal(minutesAt(hhmm(405)), 405)
})
