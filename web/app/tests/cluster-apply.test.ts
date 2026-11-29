import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterLampsChannel, Operation } from '../src/api/types.js'
import {
  type ApplyPorts,
  type Outcome,
  RELAY_BATCH_MAX,
  draftAfter,
  fieldErrors,
  planApply,
  removeMayHaveLanded,
  removeStep,
  runApply,
  runRemove,
} from '../src/screens/cluster-apply.js'
import {
  type Draft,
  EMPTY_DRAFT,
  chooseAuto,
  draftItems,
  draftOnRead,
  editLamps,
  editName,
  editPart,
  nodePartOf,
  partKey,
} from '../src/screens/cluster-records.js'
import { CH2, CH20, CH5, CH9, part, rec, taken, view } from './cluster-fixtures.js'

const k = (r: typeof CH2, node: number) => partKey('channel', r, node)
const conflict = (cause: string) => Object.assign(new Error(cause), { status: 409, code: 'conflict' })

type Answer = unknown | Error
type Script = (call: string) => Answer

function ports(script: Script = () => undefined, ops: Record<string, Partial<Operation>> = {}) {
  const sent: string[] = []
  const answer = async (call: string) => {
    sent.push(call)
    const a = script(call)
    if (a instanceof Error) throw a
    return a
  }
  const p: ApplyPorts = {
    rename: (_k, n, name) => answer(`rename CH${n} ${name}`),
    unlink: (_k, node, local) => answer(`unlink N${node} G${local}`),
    link: (_k, node, local, body) => answer(`link N${node} G${local} send=${body.send} accept=${body.accept}`),
    lamps: (node, chs: ClusterLampsChannel[]) => answer(`lamps N${node} ${chs.map((c) => `CH${c.number}[${c.virtual_lamps.join(',')}]`).join(' ')}`),
    follow: async (acc) => ({ operation_id: acc.operation_id, type: acc.type, status: 'succeeded', ...ops[acc.operation_id] }) as Operation,
    refusal: (e) => `refused: ${(e as Error).message}`,
    sleep: async () => undefined,
    progress: () => undefined,
  }
  return { p, sent }
}

const own = (id: string) => ({ operation_id: id, type: 'cluster_lamps' })
const relay = (id: string) => ({ operation_id: id, type: 'cluster_relay' })
const relayOp = (outcome: string, over: Record<string, unknown> = {}): Partial<Operation> => ({
  type: 'cluster_relay',
  status: 'succeeded',
  result: { outcome: outcome as never, ...over },
})

function auto(d: Draft, r: typeof CH2, node: number, ids: number[]): Draft {
  return editLamps(chooseAuto(d, k(r, node), null), k(r, node), null, () => ids)
}

test('the plan runs this node first, then the others in order; renames, unlinks, links, lamps, flags within a node', () => {
  const all = [part(CH2, 3), taken(CH5, 7, [1], { node: 2 }), part(CH9, 4, { node: 1 })]
  let d = editName(EMPTY_DRAFT, 'channel', CH20, 'Office 2')
  d = editPart(d, k(CH5, 2), nodePartOf(CH5, all, 2), { send: false })
  d = editLamps(d, k(CH5, 2), nodePartOf(CH5, all, 2), (ids) => [...ids, 2])
  d = auto(d, CH9, 1, [5])
  d = editPart(d, k(CH2, 0), nodePartOf(CH2, all, 0), { local: 6 })
  const plan = planApply(d, view(all).records, view(all).all, 0)
  const ops = plan.steps.map((s) => (s.op === 'lamps' ? `lamps N${s.node}` : `${s.op} N${s.node}`))
  assert.deepEqual(ops, ['unlink N0', 'link N0', 'rename N1', 'unlink N1', 'lamps N1', 'lamps N2', 'flags N2'])
})

test('one lamp batch per node; a relayed batch carries at most two channels, an own one all of them', () => {
  let d = EMPTY_DRAFT
  for (const r of [CH2, CH5, CH9]) d = auto(d, r, 0, [1])
  for (const r of [CH2, CH5, CH9]) d = auto(d, r, 3, [1])
  const steps = planApply(d, view().records, view().all, 0).steps.filter((s) => s.op === 'lamps')
  const sizes = steps.map((s) => (s.op === 'lamps' ? `N${s.node}:${s.entries.length}` : ''))
  assert.equal(RELAY_BATCH_MAX, 2)
  assert.deepEqual(sizes, ['N0:3', 'N3:2', 'N3:1'])
})

test('a batch that adds goes before one that only removes, so no lamp is stranded between channels', () => {
  const all = [taken(CH2, 3, [1, 2], { node: 1 }), taken(CH5, 4, [7], { node: 1 }), taken(CH9, 5, [8], { node: 1 })]
  let d = editLamps(EMPTY_DRAFT, k(CH2, 1), nodePartOf(CH2, all, 1), () => [1])
  d = editLamps(d, k(CH9, 1), nodePartOf(CH9, all, 1), (ids) => [...ids, 2])
  d = editLamps(d, k(CH5, 1), nodePartOf(CH5, all, 1), (ids) => [...ids, 9])
  const steps = planApply(d, view(all).records, view(all).all, 0).steps
  const batches = steps.map((s) => (s.op === 'lamps' ? s.entries.map((e) => e.channel.number) : []))
  assert.deepEqual(batches, [[5, 9], [2]])
})

test('an empty new part and a taken part left with no lamp are refused on the page', () => {
  const all = [taken(CH2, 3, [1])]
  let d = editLamps(EMPTY_DRAFT, k(CH2, 0), nodePartOf(CH2, all, 0), () => [])
  d = editLamps(chooseAuto(d, k(CH5, 0), null), k(CH5, 0), null, () => [])
  const texts = planApply(d, view(all).records, view(all).all, 0).steps.map((s) => (s.op === 'refuse' ? s.text : s.op))
  assert.deepEqual(texts, [
    'The last lamp leaves the channel with Remove, which frees the group.',
    'A new part needs at least one lamp: add lamps, or choose a group.',
  ])
})

test('own lamps: written, waiting and failed are told per lamp, and the draft moves to pending', async () => {
  const d = auto(EMPTY_DRAFT, CH2, 0, [1, 2, 3])
  const { p, sent } = ports(() => own('op1'), {
    op1: {
      status: 'succeeded',
      result: {
        parts: [{ adapter: 0, channel: 2, group: 9, stage: 'done' as never }],
        programmed: [{ virtual_lamp_id: 1, group_id: 9, action: 'add' }],
        waiting: [{ virtual_lamp_id: 2, group_id: 9, action: 'add' }],
        failed: [{ virtual_lamp_id: 3, group_id: 9, action: 'add', reason: 'no answer' }] as never,
      },
    },
  })
  const out = await runApply(planApply(d, view().records, view().all, 0), p, (_n, id) => `VL${id}`)
  assert.deepEqual(sent, ['lamps N0 CH2[1,2,3]'])
  assert.equal(out[0].verdict, 'partial')
  assert.equal(out[0].text, '1 of 3 lamps written in G9. VL2 waiting: the gear has not confirmed it yet. VL3 failed: no answer.')
  const after = draftAfter(d, out)
  assert.equal(draftItems(after).length, 0, 'what landed leaves the edits')
  assert.deepEqual(after.pending.lamps[k(CH2, 0)], [1, 2, 3], 'until the read shows it')
})

test('own lamps failing keep the draft at its field with the cause in words and a remedy', async () => {
  const d = auto(EMPTY_DRAFT, CH2, 0, [1])
  const { p } = ports(() => own('op1'), { op1: { status: 'failed', error: { code: 'conflict', message: 'cluster_no_free_group' } } })
  const out = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.equal(out[0].verdict, 'failed')
  assert.equal(out[0].text, 'No free DALI group on the node: every group is used on its bus.')
  assert.deepEqual(out[0].remedy, { kind: 'free', node: 0 })
  const after = draftAfter(d, out)
  assert.deepEqual(Object.keys(after.parts), [k(CH2, 0)])
  assert.deepEqual(Object.keys(after.lamps), [k(CH2, 0)])
  assert.equal(fieldErrors(out)[k(CH2, 0)]?.lamps?.text, out[0].text)
})

const RELAY_CASES: [string, Partial<Operation>, string, string][] = [
  ['applied', relayOp('applied'), 'done', 'pending'],
  ['refused', relayOp('refused', { status: 409, error: 'conflict', message: 'cluster_group_edits_pending' }), 'refused', 'kept'],
  ['unreachable', relayOp('unreachable', { cause: 'connect_failed' }), 'unreachable', 'kept'],
  ['unknown', relayOp('unknown'), 'unknown', 'kept with a note'],
  ['not applied', relayOp('not_applied'), 'not_applied', 'kept'],
]

for (const [name, op, verdict, fate] of RELAY_CASES) {
  test(`a relayed lamp batch ${name}: verdict ${verdict}, draft ${fate}`, async () => {
    const d = auto(EMPTY_DRAFT, CH2, 1, [4])
    const { p } = ports(() => relay('r1'), { r1: op })
    const out = await runApply(planApply(d, view().records, view().all, 0), p)
    assert.equal(out.length, 1)
    assert.equal(out[0].verdict, verdict)
    const after = draftAfter(d, out)
    const key = k(CH2, 1)
    if (fate === 'kept') {
      assert.deepEqual(after.lamps[key], [4])
      assert.ok(fieldErrors(out)[key]?.lamps)
    } else if (fate === 'kept with a note') {
      assert.deepEqual(after.lamps[key], [4], 'still an edit, so a later Apply can send it again')
      assert.equal(after.pending.lamps[key], undefined)
      assert.equal(fieldErrors(out)[key], undefined, 'unknown is not drawn as failed')
    } else {
      assert.equal(after.lamps[key], undefined)
      assert.deepEqual(after.pending.lamps[key], [4])
      assert.equal(fieldErrors(out)[key], undefined, 'neither applied nor unknown is drawn as failed')
    }
    assert.equal('lamps:' + key in after.notes, fate === 'kept with a note')
  })
}

test('relay outcomes are told in words: the neighbour’s refusal verbatim, unreachable with its cause', async () => {
  const d = auto(auto(EMPTY_DRAFT, CH2, 1, [4]), CH5, 2, [6])
  const { p } = ports((call) => (call.startsWith('lamps N1') ? relay('r1') : relay('r2')), {
    r1: relayOp('refused', { status: 409, error: 'conflict', message: 'cluster_group_edits_pending' }),
    r2: relayOp('unreachable', { cause: 'connect_failed' }),
  })
  const out = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.match(out[0].text, /^Node 1 refused: /)
  assert.equal(out[0].word, '409 conflict · cluster_group_edits_pending')
  assert.deepEqual(out[0].remedy, { kind: 'groups', node: 1 })
  assert.equal(out[1].text, 'Not sent: node 2 could not be reached (the connection failed).')
})

test('a silent node: nothing sent, its own words', async () => {
  const d = auto(EMPTY_DRAFT, CH2, 1, [4])
  const { p } = ports(() => conflict('cluster_node_silent'))
  const out = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.equal(out[0].verdict, 'not_sent')
  assert.match(out[0].text, /Node 1 is silent, so nothing was sent/)
})

test('a batch already running is retried, then reported', async () => {
  const d = auto(EMPTY_DRAFT, CH2, 0, [4])
  let calls = 0
  const { p } = ports(() => (++calls < 3 ? conflict('cluster_lamps_in_progress') : own('op1')))
  const out = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.equal(calls, 3)
  assert.equal(out[0].verdict, 'done')
})

test('after a batch on a node fails, a later batch that removes lamps there is held back', async () => {
  const all = [taken(CH9, 5, [8, 9], { node: 1 })]
  let d = auto(EMPTY_DRAFT, CH2, 1, [1])
  d = auto(d, CH5, 1, [2])
  d = editLamps(d, k(CH9, 1), nodePartOf(CH9, all, 1), () => [8])
  const { p, sent } = ports(() => relay('r1'), { r1: relayOp('not_applied') })
  const out = await runApply(planApply(d, view(all).records, view(all).all, 0), p)
  assert.deepEqual(sent, ['lamps N1 CH2[1] CH5[2]'])
  assert.deepEqual(out.map((o) => o.verdict), ['not_applied', 'not_applied', 'held'])
  assert.match(out[2].text, /no lamp is taken out of a channel there/)
})

test('an unknown batch also holds back a later removing batch: the node may still apply the first', async () => {
  const all = [taken(CH9, 5, [8, 9], { node: 1 })]
  let d = auto(auto(EMPTY_DRAFT, CH2, 1, [1]), CH5, 1, [2])
  d = editLamps(d, k(CH9, 1), nodePartOf(CH9, all, 1), () => [8])
  const { p } = ports(() => relay('r1'), { r1: relayOp('unknown') })
  const out = await runApply(planApply(d, view(all).records, view(all).all, 0), p)
  assert.deepEqual(out.map((o) => o.verdict), ['unknown', 'unknown', 'held'])
})

test('a linked group’s lamps are written into it in place: one batch, no unlink, the part stays linked', async () => {
  const linked = part(CH2, 3, { accept: true, lamps: [{ virtual_lamp_id: 4, mark: 'written' }, { virtual_lamp_id: 6, mark: 'written' }] })
  const d = editLamps(EMPTY_DRAFT, k(CH2, 0), linked, (ids) => [...ids.filter((id) => id !== 6), 5])
  const v = view([linked])
  const { p, sent } = ports((call) => (call.startsWith('lamps') ? own('op1') : undefined))
  const out = await runApply(planApply(d, v.records, v.all, 0), p)
  assert.deepEqual(sent, ['lamps N0 CH2[4,5]'])
  assert.deepEqual(out.map((o) => [o.what, o.verdict]), [['lamps', 'done']])
  assert.equal(Object.keys(d.parts).length, 0, 'no part edit: the link stays as it is')
})

test('a relayed lamp batch for a neighbour’s linked group is sent without an unlink', async () => {
  const linked = part(CH2, 3, { node: 1, lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const d = editLamps(EMPTY_DRAFT, k(CH2, 1), linked, (ids) => [...ids, 5])
  const v = view([linked])
  const { p, sent } = ports(() => relay('r1'), { r1: relayOp('applied') })
  await runApply(planApply(d, v.records, v.all, 0), p)
  assert.deepEqual(sent, ['lamps N1 CH2[4,5]'])
})

test('emptying a linked group in the channel is refused before anything is sent: Remove unlinks it', () => {
  const linked = part(CH2, 3, { lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const d = editLamps(EMPTY_DRAFT, k(CH2, 0), linked, () => [])
  const v = view([linked])
  const steps = planApply(d, v.records, v.all, 0).steps
  assert.deepEqual(steps.map((s) => s.op), ['refuse'])
  assert.match((steps[0] as { text: string }).text, /A linked group keeps at least one lamp: Remove unlinks G3 and leaves its lamps in it/)
})

test('turning a linked group’s part Automatic unlinks it, writes the lamps, and links it again if nothing was taken', async () => {
  const linked = part(CH2, 3, { accept: true, lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 0), linked), k(CH2, 0), linked, (ids) => [...ids, 5])
  const v = view([linked])
  const failed = ports((call) => (call.startsWith('lamps') ? own('op1') : undefined), {
    op1: { status: 'failed', error: { code: 'conflict', message: 'cluster_no_free_group' } },
  })
  const out = await runApply(planApply(d, v.records, v.all, 0), failed.p)
  assert.deepEqual(failed.sent, ['unlink N0 G3', 'lamps N0 CH2[4,5]', 'link N0 G3 send=true accept=true'])
  assert.deepEqual(out.map((o) => [o.what, o.verdict]), [['step', 'done'], ['lamps', 'failed'], ['step', 'restored']])
  assert.match(out[2].text, /G3 is linked to CH2 again, as it was/)
  assert.deepEqual(Object.keys(draftAfter(d, out).lamps), [k(CH2, 0)], 'the edit stays to try again')
})

test('a linked group is not linked again when the lamp batch’s end is unknown', async () => {
  const linked = part(CH2, 3, { node: 1, lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 1), linked), k(CH2, 1), linked, (ids) => [...ids, 5])
  const v = view([linked])
  const { p, sent } = ports((call) => (call.startsWith('lamps') ? relay('r2') : relay('r1')), {
    r1: relayOp('applied'),
    r2: relayOp('unknown'),
  })
  const out = await runApply(planApply(d, v.records, v.all, 0), p)
  assert.deepEqual(sent, ['unlink N1 G3', 'lamps N1 CH2[4,5]'])
  assert.equal(out[1].verdict, 'unknown')
})

test('a refused unlink of a linked group sends no lamp batch', async () => {
  const linked = part(CH2, 3, { lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 0), linked), k(CH2, 0), linked, (ids) => [...ids, 5])
  const v = view([linked])
  const { p, sent } = ports(() => conflict('cluster_record_not_live'))
  const out = await runApply(planApply(d, v.records, v.all, 0), p)
  assert.deepEqual(sent, ['unlink N0 G3'])
  assert.deepEqual(out.map((o) => o.verdict), ['refused', 'held'])
})

test('a refused move keeps its old group, so a link that counted on it is held back', async () => {
  const all = [part(CH2, 1), part(CH5, 5)]
  let d = editPart(EMPTY_DRAFT, k(CH2, 0), nodePartOf(CH2, all, 0), { local: 5 })
  d = editPart(d, k(CH9, 0), null, { local: 1 })
  const { p, sent } = ports()
  const out = await runApply(planApply(d, view(all).records, view(all).all, 0), p)
  assert.deepEqual(sent, [])
  assert.deepEqual(out.map((o) => o.verdict), ['refused', 'held'])
  assert.match(out[1].text, /G1 was not linked: it is still the part of another record/)
})

test('a renamed record of another node goes through its relay; a stale revision drops the edit', async () => {
  let d = editName(EMPTY_DRAFT, 'channel', CH20, 'Office 2')
  d = editName(d, 'channel', CH5, 'Hall 2')
  const { p } = ports((call) => (call.includes('CH20') ? relay('r1') : conflict('cluster_stale_revision')), { r1: relayOp('applied') })
  const out: Outcome[] = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.deepEqual(out.map((o) => [o.item, o.verdict, o.stale]), [['CH5 name', 'refused', true], ['CH20 name', 'done', false]])
  const after = draftAfter(d, out)
  assert.deepEqual(Object.keys(after.names), [])
  assert.deepEqual(Object.keys(after.pending.names).length, 1)
})

test('an unknown edit stays in the draft with its note until a read shows it; a newer edit beats it', () => {
  const d = auto(EMPTY_DRAFT, CH2, 1, [4])
  const unknown = { key: k(CH2, 1), item: '', node: 1, what: 'lamps' as const, verdict: 'unknown' as const, text: '', word: null, stale: false, remedy: null }
  const pend = draftAfter(d, [unknown])
  assert.ok(pend.notes[`lamps:${k(CH2, 1)}`])
  assert.equal(draftItems(pend).length, 1, 'counted, so Apply can send it again if it did not land')
  const notYet = draftOnRead(pend, view([]))
  assert.deepEqual(notYet.lamps[k(CH2, 1)], [4], 'a read that does not show it keeps it')
  assert.ok(notYet.notes[`lamps:${k(CH2, 1)}`])
  const newer = editLamps(pend, k(CH2, 1), null, () => [4, 5])
  assert.deepEqual(newer.lamps[k(CH2, 1)], [4, 5])
  assert.equal(newer.notes[`lamps:${k(CH2, 1)}`], undefined)
  const landed = draftOnRead(pend, view([taken(CH2, 9, [4], { node: 1 })]))
  assert.equal(draftItems(landed).length, 0)
  assert.deepEqual(landed.notes, {})
  const failedLater = draftAfter(pend, [{ ...unknown, verdict: 'refused' }])
  assert.equal(failedLater.notes[`lamps:${k(CH2, 1)}`], undefined, 'a definite answer replaces the note')
})

test('a channel of another node keeps its record when the node’s lamps move: a part on two nodes is two keys', () => {
  const two = rec(3)
  const d = auto(auto(EMPTY_DRAFT, two, 0, [1]), two, 1, [2])
  assert.deepEqual(draftItems(d).map((i) => i.label), ['CH3 part on node 0', 'CH3 part on node 1'])
})

test('removing a taken part follows its operation; removing a linked part only unlinks', async () => {
  const takenStep = removeStep('channel', k(CH2, 0), 'CH2 part on node 0', 0, 3)
  const t = ports(() => own('op1'), { op1: { status: 'running' } })
  const pending = await runRemove(takenStep, true, 'G3', 0, t.p)
  assert.deepEqual(t.sent, ['unlink N0 G3'])
  assert.equal(pending[0].verdict, 'unknown', 'not drawn as done before the operation says so')
  const done = await runRemove(takenStep, true, 'G3', 0, ports(() => own('op2')).p)
  assert.equal(done[0].text, 'Removed: G3 is free again and its lamps were taken out of it on the gear.')
  const linked = await runRemove(removeStep('channel', k(CH2, 0), 'CH2 part on node 0', 0, 3), false, 'G3', 0, ports(() => null).p)
  assert.equal(linked[0].text, 'Unlinked: G3 stays an ordinary group, with its lamps.')
  const far = ports(() => relay('r1'), { r1: relayOp('unknown') })
  const relayed = await runRemove(removeStep('channel', k(CH2, 1), 'CH2 part on node 1', 1, 3), true, 'G3', 0, far.p)
  assert.equal(relayed[0].verdict, 'unknown')
  assert.equal(relayed[0].text, "Sent, no answer yet — node 1's next announcement decides.")
})

test('losing the operation while following it is unknown, never failed, and keeps the draft with a note', async () => {
  const d = auto(auto(EMPTY_DRAFT, CH2, 0, [4]), CH5, 1, [6])
  const { p } = ports((call) => (call.startsWith('lamps N0') ? own('op1') : relay('r1')))
  p.follow = async () => {
    throw new Error('network')
  }
  const out = await runApply(planApply(d, view().records, view().all, 0), p)
  assert.deepEqual(out.map((o) => o.verdict), ['unknown', 'unknown'])
  assert.equal(out[1].text, "Sent, no answer yet — node 1's next announcement decides.")
  const after = draftAfter(d, out)
  assert.equal(draftItems(after).length, 2)
  assert.deepEqual(Object.keys(after.notes).sort(), [`lamps:${k(CH2, 0)}`, `lamps:${k(CH5, 1)}`, `parts:${k(CH2, 0)}`, `parts:${k(CH5, 1)}`].sort())
  assert.deepEqual(fieldErrors(out), {})
})

test('a channel that takes a lamp out waits for the channel that adds it, so a failed batch holds it back', async () => {
  const all = [taken(CH2, 3, [12], { node: 1 }), taken(CH5, 4, [7], { node: 1 }), taken(CH9, 5, [9], { node: 1 })]
  let d = editLamps(EMPTY_DRAFT, k(CH2, 1), nodePartOf(CH2, all, 1), () => [11])
  d = editLamps(d, k(CH5, 1), nodePartOf(CH5, all, 1), (ids) => [...ids, 8])
  d = editLamps(d, k(CH9, 1), nodePartOf(CH9, all, 1), (ids) => [...ids, 12])
  const plan = planApply(d, view(all).records, view(all).all, 0)
  const batches = plan.steps.map((s) => (s.op === 'lamps' ? s.entries.map((e) => e.channel.number) : []))
  assert.deepEqual(batches, [[5, 9], [2]], 'CH2 gives lamp 12 to CH9, so it goes after CH9')
  const { p, sent } = ports(() => relay('r1'), { r1: relayOp('refused', { status: 409, error: 'conflict', message: 'cluster_group_edits_pending' }) })
  const out = await runApply(plan, p)
  assert.equal(sent.length, 1)
  assert.equal(out.find((o) => o.key === k(CH2, 1))?.verdict, 'held')
})

test('a removed taken part with lamps the gear did not confirm is not told as cleared; a relayed one is told as accepted', async () => {
  const step = removeStep('channel', k(CH2, 0), 'CH2 part on node 0', 0, 3)
  const cells = { waiting: [{ virtual_lamp_id: 4, group_id: 3 }], failed: [{ virtual_lamp_id: 5, group_id: 3, reason: 'no_answer' }] }
  const own0 = await runRemove(step, true, 'G3', 0, ports(() => own('op1'), { op1: { result: cells as never } }).p)
  assert.equal(own0[0].verdict, 'partial')
  assert.equal(own0[0].text, 'G3 is free in the registry. N0·VL4 waiting: the gear has not confirmed leaving G3 yet. N0·VL5 failed: no_answer.')
  const far = await runRemove(removeStep('channel', k(CH2, 1), 'CH2 part on node 1', 1, 3), true, 'G3', 0, ports(() => relay('r1'), { r1: relayOp('applied') }).p)
  assert.equal(far[0].text, 'Accepted by node 1: it frees G3 and takes its lamps out of it on its gear; its next announcement shows the part gone.')
})

test('a relayed lamp batch the neighbour accepted is told as accepted, not as written', async () => {
  const { p } = ports(() => relay('r1'), { r1: relayOp('applied') })
  const out = await runApply(planApply(auto(EMPTY_DRAFT, CH2, 1, [4]), view().records, view().all, 0), p)
  assert.equal(out[0].text, 'Accepted by node 1: it writes the lamps on its gear, and its next announcement shows them.')
})

test('an uncommitted own batch is unknown: the old link is not restored over a part that may be saved', async () => {
  const all = [part(CH2, 3)]
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 0), nodePartOf(CH2, all, 0)), k(CH2, 0), nodePartOf(CH2, all, 0), () => [4])
  const { p, sent } = ports((call) => (call.startsWith('lamps') ? own('op1') : undefined), {
    op1: { status: 'failed', error: { message: 'cluster_lamps_uncommitted' } as never },
  })
  const out = await runApply(planApply(d, view(all).records, view(all).all, 0), p)
  assert.deepEqual(sent, ['unlink N0 G3', 'lamps N0 CH2[4]'])
  assert.equal(out.at(-1)?.verdict, 'unknown')
})

test('a group an Automatic conversion frees in this Apply is not linked elsewhere in the same Apply', () => {
  const all = [part(CH2, 3)]
  let d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 0), nodePartOf(CH2, all, 0)), k(CH2, 0), nodePartOf(CH2, all, 0), () => [4])
  d = editPart(d, k(CH5, 0), null, { local: 3 })
  const steps = planApply(d, view(all).records, view(all).all, 0).steps
  const refused = steps.find((s) => s.op === 'refuse' && s.key === k(CH5, 0))
  assert.ok(refused && refused.op === 'refuse' && refused.text.startsWith('G3 leaves CH2 in this Apply'))
  assert.ok(!steps.some((s) => s.op === 'link' && s.key === k(CH5, 0)))
})

test('a restore with no answer is told as sent, never as failed', async () => {
  const all = [part(CH2, 3, { node: 1 })]
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k(CH2, 1), nodePartOf(CH2, all, 1)), k(CH2, 1), nodePartOf(CH2, all, 1), () => [4])
  const script = (call: string) => relay(call.startsWith('lamps') ? 'r2' : call.startsWith('link') ? 'r3' : 'r1')
  const { p } = ports(script, { r1: relayOp('applied'), r2: relayOp('refused', { status: 409, error: 'conflict', message: 'cluster_no_free_group' }), r3: relayOp('unknown') })
  const out = await runApply(planApply(d, view(all).records, view(all).all, 0), p)
  const restore = out.at(-1)!
  assert.equal(restore.verdict, 'unknown')
  assert.ok(restore.text.startsWith('Linking G3 again was sent: '))
})

test('a removal that landed or may have landed drops the part from the draft; a definite refusal keeps it', async () => {
  const step = removeStep('channel', k(CH2, 1), 'CH2 part on node 1', 1, 3)
  const run = (op: Partial<Operation>) => runRemove(step, false, 'G3', 0, ports(() => relay('r1'), { r1: op }).p)
  assert.equal(removeMayHaveLanded(await run(relayOp('applied'))), true)
  assert.equal(removeMayHaveLanded(await run(relayOp('unknown'))), true, 'the part may be gone: a kept edit would link it again')
  assert.equal(removeMayHaveLanded(await run(relayOp('refused', { status: 409, error: 'conflict', message: 'cluster_part_taken' }))), false)
  assert.equal(removeMayHaveLanded(await run(relayOp('not_applied'))), false)
})
