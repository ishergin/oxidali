import assert from 'node:assert/strict'
import test from 'node:test'

import { askedWhom, takeoverWarning } from '../src/screens/redundancy-view.js'

test('a standby says whether the group it asks has ever answered', () => {
  const proved = askedWhom(true, 31, true)
  assert.deepEqual([proved.who, proved.answer], ['group 31', 'has answered'])
  const unproved = askedWhom(true, 31, false)
  assert.deepEqual([unproved.who, unproved.answer], ['group 31', 'no answer yet'])
  assert.match(unproved.hint, /then the whole segment/)
})

test('a controller that asks nobody has no answer to show', () => {
  assert.deepEqual([askedWhom(false, 31, false).who, askedWhom(false, 31, false).answer], ['group 31', null])
  assert.equal(askedWhom(false, 31, true).answer, null)
})

test('without a group the whole segment is asked', () => {
  const asked = askedWhom(true, null, false)
  assert.deepEqual([asked.who, asked.answer], ['the whole segment', null])
  assert.match(asked.hint, /does not know would hide a dead one/)
})

test('the warning names the buttons and the group that ends it', () => {
  const warning = takeoverWarning('armed_buttons', [5, 6, 9], 31)
  assert.match(warning ?? '', /^Buttons SA\u00a005, SA\u00a006 and SA\u00a009 answer the question/)
  assert.match(warning ?? '', /answers in group\u00a031/)
  assert.match(takeoverWarning('armed_buttons', [5], 31) ?? '', /^Button SA\u00a005 answers the question/)
})

test('without a number the warning names no group', () => {
  const warning = takeoverWarning('armed_buttons', [5], null)
  assert.match(warning ?? '', /a group of their own/)
  assert.doesNotMatch(warning ?? '', /null/)
})

test('an answer from an unknown device outside the group is a warning of its own', () => {
  const warning = takeoverWarning('segment_answered', [], 31)
  assert.match(warning ?? '', /^Group\u00a031 was silent and something else on the bus answered/)
  assert.match(warning ?? '', /answers in group\u00a031/)
  assert.doesNotMatch(warning ?? '', /Button/)
})

test('armed buttons alone are no warning once the group has answered', () => {
  assert.equal(takeoverWarning(null, [5], 31), null)
})
