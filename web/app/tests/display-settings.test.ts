import assert from 'node:assert/strict'
import test from 'node:test'

import type { DisplaySettings } from '../src/api/types.js'
import { fieldPatch } from '../src/screens/field-edits.js'
import {
  typedScreensaver,
  withPageToggled,
} from '../src/screens/display-settings.js'

const stored: DisplaySettings = {
  enabled: true,
  i2c_address: 0x3c,
  rotation_deg: 0,
  screensaver_timeout_s: 0,
  pages: ['summary'],
}

test('a screensaver time is taken only where the server takes it', () => {
  assert.deepEqual(['0', '10', '86400'].map(typedScreensaver), [{ value: 0 }, { value: 10 }, { value: 86_400 }])
})

test('any other screensaver time is refused with what it takes, never moved to the nearest one', () => {
  for (const raw of ['-5', '1', '9', '86401', 'abc']) {
    assert.deepEqual(typedScreensaver(raw), { refusal: `${raw} is not taken: 0 for never, or 10 to 86400` }, raw)
  }
  assert.deepEqual(typedScreensaver(''), { refusal: 'a number is needed: 0 for never, or 10 to 86400' })
})

test('switching a page on places it in the order the panel shows them', () => {
  assert.deepEqual(withPageToggled(['bus'], 'summary'), ['summary', 'bus'])
  assert.deepEqual(withPageToggled(['summary', 'bus'], 'network'), ['summary', 'network', 'bus'])
  assert.deepEqual(withPageToggled(['activity', 'summary'], 'bus'), ['summary', 'bus', 'activity'])
})

test('switching the only page off leaves an empty set rather than refusing', () => {
  assert.deepEqual(withPageToggled(['summary'], 'summary'), [])
})

test('an untouched form sends nothing', () => {
  assert.deepEqual(fieldPatch({ ...stored, pages: ['summary'] }, stored), {})
})

test('the patch carries only the fields that differ from the controller', () => {
  const next: DisplaySettings = { ...stored, rotation_deg: 180, screensaver_timeout_s: 300 }
  assert.deepEqual(fieldPatch(next, stored), { rotation_deg: 180, screensaver_timeout_s: 300 })
})

test('a changed page set goes out whole, in the panel order', () => {
  const next: DisplaySettings = { ...stored, pages: withPageToggled(stored.pages, 'bus') }
  assert.deepEqual(fieldPatch(next, stored), { pages: ['summary', 'bus'] })
})

test('turning the panel off is a change even when nothing else moves', () => {
  assert.deepEqual(fieldPatch({ ...stored, enabled: false }, stored), { enabled: false })
})
