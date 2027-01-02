import assert from 'node:assert/strict'
import test from 'node:test'

import {
  fieldPatch,
  fieldsOnScreen,
  sameValue,
  sendFieldsOnFreshRead,
  withFieldEdit,
  withoutSent,
} from '../src/screens/field-edits.js'

const stored = {
  dt8_auto_activation_repair: true,
  application_active: true,
  device_short_address: 5 as number | null,
}

test('an untouched record sends nothing', () => {
  assert.deepEqual(fieldPatch({}, stored), {})
})

test('a field the wire changed under an open draft is shown as it is now and never sent', () => {
  const edits = withFieldEdit({}, { dt8_auto_activation_repair: false }, stored)
  assert.ok(edits)
  const stoodDown = { ...stored, application_active: false, device_short_address: 9 }
  assert.equal(fieldsOnScreen(edits, stoodDown).application_active, false)
  assert.equal(fieldsOnScreen(edits, stoodDown).device_short_address, 9)
  assert.deepEqual(fieldPatch(edits, stoodDown), { dt8_auto_activation_repair: false })
})

test('an edit back to the value shown keeps no draft, so the screen follows the controller', () => {
  const edits = withFieldEdit({}, { application_active: false }, stored)
  assert.ok(edits)
  assert.equal(withFieldEdit(edits, { application_active: true }, stored), null)
})

test('a draft the controller has caught up with is dropped', () => {
  const edits = withFieldEdit({}, { device_short_address: null }, stored)
  assert.ok(edits)
  assert.equal(withFieldEdit(edits, {}, { ...stored, device_short_address: null }), null)
})

test('the patch is taken against a fresh read, and nothing is sent when the controller already holds it', async () => {
  const edits = { device_short_address: 7, application_active: false }
  const sent: object[] = []
  const send = async (patch: object) => {
    sent.push(patch)
  }
  const fresh = async () => ({ ...stored, application_active: false })
  assert.deepEqual(await sendFieldsOnFreshRead(edits, fresh, send), { device_short_address: 7 })
  assert.deepEqual(sent, [{ device_short_address: 7 }])
  const caughtUp = async () => ({ ...stored, application_active: false, device_short_address: 7 })
  assert.deepEqual(await sendFieldsOnFreshRead(edits, caughtUp, send), {})
  assert.equal(sent.length, 1)
})

test('an edit made while Apply was in flight outlives it, and what was sent is cleared', () => {
  const sent = { dt8_auto_activation_repair: false, device_short_address: 7 }
  const now = { dt8_auto_activation_repair: false, device_short_address: 8, application_active: false }
  assert.deepEqual(withoutSent(now, sent), { device_short_address: 8, application_active: false })
  assert.equal(withoutSent(sent, sent), null)
})

test('editing a probe interval leaves concurrent peer and role changes in place', async () => {
  const initial = { role: 'primary', peer_url: 'http://old', probe_interval_ms: 2000 }
  const edits = withFieldEdit({}, { probe_interval_ms: 3000 }, initial)
  assert.ok(edits)
  const latest = { ...initial, role: 'standby', peer_url: 'http://new' }
  assert.deepEqual(fieldsOnScreen(edits, latest), { ...latest, probe_interval_ms: 3000 })
  const sent: object[] = []
  await sendFieldsOnFreshRead(edits, async () => latest, async (patch) => sent.push(patch))
  assert.deepEqual(sent, [{ probe_interval_ms: 3000 }])
})

test('equal page lists from separate reads do not turn a rotation change into a page write', async () => {
  const initial = { rotation_deg: 0, pages: ['summary'] }
  const edits = withFieldEdit({ rotation_deg: 180 }, { pages: ['summary'] }, initial)
  assert.deepEqual(edits, { rotation_deg: 180 })
  const latest = { ...initial, pages: ['network', 'activity'] }
  assert.deepEqual(fieldsOnScreen(edits, latest), { ...latest, rotation_deg: 180 })
  const sent: object[] = []
  await sendFieldsOnFreshRead(edits, async () => latest, async (patch) => sent.push(patch))
  assert.deepEqual(sent, [{ rotation_deg: 180 }])
})

test('a group list already stored by another tab needs no PATCH', async () => {
  const edits = { attribute_groups_default: ['common_102', 'dt6_led'] }
  const latest = { attribute_groups_default: [...edits.attribute_groups_default] }
  assert.equal(withFieldEdit(edits, {}, latest), null)
  const patch = await sendFieldsOnFreshRead(edits, async () => latest, async () => assert.fail('unnecessary write'))
  assert.deepEqual(patch, {})
})

test('changing a list while a write runs retains only the more recent edit', () => {
  const sent = { pages: ['summary'] }
  assert.equal(withoutSent({ pages: ['summary'] }, sent), null)
  assert.deepEqual(withoutSent({ pages: ['bus'] }, sent), { pages: ['bus'] })
})

test('lists of records are compared by what they say, and a field left out is a field unset', () => {
  const target = { scope: 'group', group_ids: [1, 2] }
  assert.equal(sameValue([target], [{ scope: 'group', group_ids: [1, 2] }]), true)
  assert.equal(sameValue([target], [{ scope: 'group', group_ids: [1] }]), false)
  assert.equal(sameValue([target], [{ ...target }, target]), false)
  assert.equal(sameValue({ scope: 'broadcast', group_ids: undefined }, { scope: 'broadcast' }), true)
  assert.equal(sameValue({ level: 0 }, {}), false)
  assert.equal(sameValue({ level: null }, {}), false)
  assert.equal(sameValue([], {}), false)
})
