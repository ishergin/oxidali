import assert from 'node:assert/strict'
import test from 'node:test'
import { applyDraft, editDraft, pendingFields } from '../src/screens/settings-draft.js'

const pages = { key: 'pages', order: ['summary', 'network', 'bus', 'activity'] } as const
const base = { pages: ['summary'], rotation_deg: 0 }

test('a new page is merged into the latest page order on screen and just before PATCH', async () => {
  const draft = editDraft(null, base, { pages: ['summary', 'bus'] }, pages)
  assert.ok(draft)
  const poll = { pages: ['summary', 'network'], rotation_deg: 180 }
  assert.deepEqual(pendingFields(draft, poll, pages), { pages: ['summary', 'network', 'bus'] })
  const fresh = { ...poll, pages: ['network', 'activity', 'future'] }
  const saved = await applyDraft(draft, async () => fresh, async (patch) => {
    assert.deepEqual(patch, { pages: ['network', 'bus', 'activity', 'future'] })
    return { ...fresh, ...patch }
  }, pages)
  assert.deepEqual(saved, { pages: ['network', 'bus', 'activity', 'future'], rotation_deg: 180 })
})

test('only locally removed groups are removed after a concurrent change', async () => {
  const groups = { key: 'attribute_groups_default', order: ['common_102', 'groups', 'dt7_switching'] } as const
  const initial = { attribute_groups_default: ['common_102', 'groups', 'future'] }
  const draft = editDraft(null, initial, { attribute_groups_default: ['groups', 'future'] }, groups)
  assert.ok(draft)
  const read = async () => ({ attribute_groups_default: ['common_102', 'dt7_switching', 'new'] })
  const saved = await applyDraft(draft, read, async (patch) => {
    assert.deepEqual(patch, { attribute_groups_default: ['dt7_switching', 'new'] })
    return { ...initial, ...patch }
  }, groups)
  assert.deepEqual(saved.attribute_groups_default, ['dt7_switching', 'new'])
})

test('conflicting removals cannot send an empty list or a partial save', async () => {
  const initial = { ...base, pages: ['summary', 'bus'] }
  const draft = editDraft(null, initial, { pages: ['bus'], rotation_deg: 180 }, pages)
  assert.ok(draft)
  const send = async () => assert.fail('invalid PATCH')
  await assert.rejects(applyDraft(draft, async () => base, send, pages), /at least one/)
  assert.deepEqual(pendingFields(draft, base, pages), { pages: [], rotation_deg: 180 })
})

test('subsequent polls retire individual changes that the controller already holds', () => {
  const first = editDraft(null, base, { pages: ['summary', 'bus', 'network'] }, pages)
  const poll = { ...base, pages: ['summary', 'network'] }
  const remaining = editDraft(first, poll, {}, pages)
  assert.ok(remaining)
  assert.deepEqual(pendingFields(remaining, base, pages), { pages: ['summary', 'bus'] })
  assert.equal(editDraft(remaining, poll, { pages: poll.pages }, pages), null)
})

test('a save uses the controller response and a no-op uses its fresh read', async () => {
  const draft = editDraft(null, base, { rotation_deg: 180 })
  assert.ok(draft)
  const result = { pages: ['network'], rotation_deg: 180 }
  assert.equal(await applyDraft(draft, async () => base, async () => result), result)
  const never = async () => assert.fail('unnecessary PATCH')
  assert.equal(await applyDraft(draft, async () => result, never), result)
})
