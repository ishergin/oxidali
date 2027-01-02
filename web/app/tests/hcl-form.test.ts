import assert from 'node:assert/strict'
import test from 'node:test'

import type { HclSchedule, HclSchedulePoint, HclTimeRef } from '../src/api/types.js'
import {
  COORDINATE_KEYPAD,
  firstProblem,
  formOf,
  NEEDS_LOCATION,
  problemsOf,
  schedulePatch,
  type ScheduleForm,
  SUN_OFFSET_FIELD,
  typedCoordinate,
  typedSunOffset,
  withPoint,
  withTimeRef,
} from '../src/screens/hcl-form.js'

const point = (time_ref: HclTimeRef, offset_minutes: number): HclSchedulePoint => ({
  time_ref,
  offset_minutes,
  level_mode: 'absolute',
  level: 100,
  color_temperature_kelvin: null,
})
const STORED: HclSchedule = {
  schedule_id: 'day',
  enabled: true,
  algorithm: 'stepped',
  active_days: ['mon'],
  location: null,
  targets: [{ adapter_id: 0, scope: 'group', group_ids: [1] }],
  points: [point('absolute', 1200)],
}
const problem = (more: Partial<ScheduleForm>) => firstProblem(problemsOf({ ...formOf(STORED), ...more }))

test('a point moved between the clock and the sun starts from a time that is right there', () => {
  assert.equal(withTimeRef([point('absolute', 1200)], 0, 'sunrise')[0].offset_minutes, 0)
  assert.equal(withTimeRef([point('sunset', -60)], 0, 'absolute')[0].offset_minutes, 720)
  assert.equal(withTimeRef([point('sunset', -60)], 0, 'sunrise')[0].offset_minutes, -60)
  assert.equal(withTimeRef([point('sunrise', 0), point('absolute', 1200)], 1, 'sunrise')[1].offset_minutes, 30)
})

test('each added point takes a time no other has, up to the last one a schedule can hold', () => {
  let points: HclSchedulePoint[] = [point('absolute', 720)]
  while (points.length < 24) points = withPoint(points)
  assert.equal(points[1].offset_minutes, 780)
  assert.equal(new Set(points.map((p) => p.offset_minutes)).size, 24)
  assert.ok(points.every((p) => p.offset_minutes >= 0 && p.offset_minutes < 1440))
})

test('minutes from the sun take either minus and are refused beyond half a day', () => {
  assert.deepEqual(typedSunOffset('−45'), { value: -45 })
  assert.deepEqual(typedSunOffset('-45'), { value: -45 })
  assert.deepEqual(typedSunOffset('soon'), { refusal: 'soon is not taken: -720 to 720' })
  assert.deepEqual(typedSunOffset('721'), { refusal: '721 is not taken: -720 to 720' })
})

test('a field that may be negative asks for a keyboard with a minus', () => {
  assert.equal(SUN_OFFSET_FIELD.inputMode, 'text')
  assert.equal(COORDINATE_KEYPAD, 'text')
})

test('coordinates take a decimal comma, and what cannot be read stays to be seen', () => {
  assert.equal(typedCoordinate(' 55,75 '), '55.75')
  assert.equal(typedCoordinate('-0.50'), '-0.5')
  assert.equal(typedCoordinate('−33,9'), '-33.9')
  assert.equal(typedCoordinate('north'), 'north')
  assert.equal(typedCoordinate(''), '')
})

test('half a location is never sent as a place', () => {
  assert.equal(problem({ coordinates: { latitude: '55.75', longitude: '' } }), 'A location is both a latitude and a longitude.')
  assert.equal(problem({ coordinates: { latitude: '', longitude: '37.6' } }), 'A location is both a latitude and a longitude.')
  assert.match(problem({ coordinates: { latitude: '91', longitude: '37.6' } }) ?? '', /^A latitude/)
  assert.match(problem({ coordinates: { latitude: '55.75', longitude: 'east' } }) ?? '', /^A longitude/)
  assert.equal(problem({ coordinates: { latitude: '55.75', longitude: '-180' } }), null)
})

test('a location is sent as a pair, cleared as a whole, and left alone when it was not touched', () => {
  const placed = { latitude: '55.75', longitude: '37.6' }
  assert.deepEqual(schedulePatch({ coordinates: placed }), { location: { latitude_deg: 55.75, longitude_deg: 37.6 } })
  assert.deepEqual(schedulePatch({ coordinates: { latitude: '', longitude: '' } }), { location: null })
  assert.deepEqual(schedulePatch({ enabled: false }), { enabled: false })
  assert.deepEqual(formOf({ ...STORED, location: { latitude_deg: 55.75, longitude_deg: 0 } }).coordinates, { latitude: '55.75', longitude: '0' })
})

test('what the controller would refuse is named before the save', () => {
  assert.equal(problem({}), null)
  assert.equal(problem({ points: [point('sunset', 0)] }), NEEDS_LOCATION)
  assert.equal(problem({ points: [point('absolute', 720), point('absolute', 720)] }), 'Two points are at 12:00: one time has one point.')
  assert.equal(problem({ points: [point('absolute', 30), point('absolute', 0)] }), null)
  assert.equal(problem({ active_days: [] }), 'A schedule runs on at least one day.')
  assert.equal(problem({ targets: [{ adapter_id: 0, scope: 'group', group_ids: [] }] }), 'A target of groups names at least one group.')
  assert.equal(problem({ targets: [{ adapter_id: 0, scope: 'broadcast' }] }), null)
})
