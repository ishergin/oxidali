import assert from 'node:assert/strict'
import test from 'node:test'

import type { RedundancyReplication } from '../src/api/types.js'
import {
  askedWhom,
  conflictText,
  pendingText,
  refusedText,
  replicationCounters,
  sliceTitle,
  takeoverWarning,
} from '../src/screens/redundancy-view.js'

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

function replication(patch: Partial<RedundancyReplication>): RedundancyReplication {
  const counters = { passes: 0, peer_unreachable: 0, pulled: 0, rejected: 0, reload_publish_failed: 0 }
  const wakes = { wakes_sent: 0, wakes_failed: 0, wakes_received: 0 }
  return { ...counters, ...wakes, pending: [], not_taken: null, conflicts: 0, conflict_slices: [], refused: [], ...patch }
}

test('a pair with nothing to settle shows no notice', () => {
  assert.equal(pendingText(replication({})), null)
  assert.equal(conflictText(replication({})), null)
})

test('a change nobody took is named with what to do about it', () => {
  const pending = ['a0/physical_devices_b1', 'a0/physical_devices_b2', 'rules_b0']
  const text = pendingText(replication({ pending, not_taken: 'peer_without_peer_url' }))
  assert.match(text ?? '', /: physical devices, rules\. .*has no peer address/)
  assert.match(pendingText(replication({ pending, not_taken: 'peer_unreachable' })) ?? '', /kept here until it does/)
})

test('settings the other controller offers and this one cannot take are named with what to do here', () => {
  assert.equal(refusedText(replication({})), null)
  const row = (slice: string, why: 'unreadable' | 'device_unknown' | 'device_in_use') => ({ slice, bytes: 9, crc32: 1, why })
  const lamps = row('a0/virtual_lamps', 'device_unknown')
  const bank = row('a0/physical_devices_b5', 'device_in_use')
  const text = (...refused: (typeof lamps)[]) => refusedText(replication({ refused })) ?? ''
  assert.match(text(lamps), /: virtual lamps\. .*does not know\. Scan the bus here\.$/)
  assert.match(text(bank), /: physical devices\. .*still uses\. Unbind the lamp .* delete the actions of the button here\.$/)
  assert.doesNotMatch(text(bank), /Scan/)
  const each = text(lamps, bank, row('rules_b0', 'unreadable'))
  assert.match(each, /: virtual lamps\. .*Scan .* physical devices\. .*Unbind .* rules\. .*cannot read them\. Update it\.$/)
})

test('a change the other controller refused says what to do there', () => {
  const text = (not_taken: 'peer_cannot_read' | 'peer_device_unknown' | 'peer_device_in_use') =>
    pendingText(replication({ pending: ['a0/virtual_lamps'], not_taken })) ?? ''
  assert.match(text('peer_cannot_read'), /cannot read them\. Update it/)
  assert.match(text('peer_device_unknown'), /does not know\. Scan the bus there\.$/)
  assert.match(text('peer_device_in_use'), /still uses\. Unbind the lamp .* delete the actions of the button there\.$/)
  assert.doesNotMatch(text('peer_device_in_use'), /Scan/)
})

test('a change both made names the settings and whose version stays', () => {
  const text = conflictText(replication({ conflicts: 1, conflict_slices: ['input_devices_b0'] }))
  assert.match(text ?? '', /: input devices\. The other controller's version stays/)
})

test('a stored part of the settings has a name a person knows', () => {
  assert.equal(sliceTitle('settings'), 'time zone')
  assert.equal(sliceTitle('a0/scene12'), 'scene 12')
  assert.equal(sliceTitle('a1/virtual_lamps'), 'virtual lamps')
  assert.equal(sliceTitle('hcl_schedules'), 'hcl schedules')
})

test('the diagnostics rows of the replication are its counters alone', () => {
  const counters = replicationCounters(replication({ conflicts: 2, pending: ['settings'], not_taken: 'waiting' }))
  assert.equal(counters.conflicts, 2)
  assert.ok(Object.values(counters).every((value) => typeof value === 'number'))
})
