import assert from 'node:assert/strict'
import test from 'node:test'

import { nextTap } from '../src/components/confirm-tap.js'
import {
  EMPTY_DRAFT,
  chooseAuto,
  deleteKey,
  draftItems,
  draftLine,
  draftOnRead,
  dropPart,
  dropRecord,
  editLamps,
  editName,
  editPart,
  editsOf,
  elsewhereText,
  finishKey,
  homeCell,
  homeName,
  holderOf,
  ignoringNodes,
  lampsShown,
  levelBody,
  localOptions,
  nodePartOf,
  nodesTakingPart,
  orphanName,
  orphansOf,
  parseRecordNumber,
  partKey,
  partNote,
  partShown,
  presetPlan,
  recallsOn,
  recordKey,
  runPreset,
  strayFace,
  unreadText,
} from '../src/screens/cluster-records.js'
import { CH2, CH20, CH5, CS0, part, rec, scenePart, taken, view } from './cluster-fixtures.js'

const k2 = (node: number) => partKey('channel', CH2, node)
const k5 = (node: number) => partKey('channel', CH5, node)

test('edits on several nodes gather in one draft, counted and named per node', () => {
  const all = [part(CH2, 3), taken(CH5, 7, [1, 2], { node: 1 })]
  let d = editName(EMPTY_DRAFT, 'channel', CH2, 'Corridor east')
  d = editPart(d, k2(0), nodePartOf(CH2, all, 0), { local: 4 })
  d = editLamps(d, k5(1), nodePartOf(CH5, all, 1), (ids) => [...ids, 3])
  d = editPart(d, partKey('scene', CS0, 2), null, { local: 1 })
  assert.equal(
    draftLine(draftItems(d)),
    '4 unsaved changes on 3 nodes · CH2 name, CH2 part on node 0, CH5 lamps on node 1, CS0 part on node 2',
  )
  assert.equal(editsOf(d, recordKey('channel', CH2)), 2)
})

test('a new Automatic part counts once: its part and its lamps are one change', () => {
  const d = editLamps(chooseAuto(EMPTY_DRAFT, k2(1), null), k2(1), null, () => [4, 6])
  assert.deepEqual(draftItems(d).map((i) => i.label), ['CH2 part on node 1'])
  assert.deepEqual(lampsShown(d, k2(1), null), [4, 6])
})

test('an edit put back to the server value leaves the draft, lamps included', () => {
  const all = [taken(CH2, 3, [1, 2])]
  const server = nodePartOf(CH2, all, 0)
  let d = editPart(EMPTY_DRAFT, k2(0), server, { send: false })
  d = editPart(d, k2(0), server, { send: true })
  d = editLamps(d, k2(0), server, (ids) => ids.filter((id) => id !== 2))
  d = editLamps(d, k2(0), server, (ids) => [...ids, 2])
  d = editName(d, 'channel', CH2, 'Corridor')
  assert.equal(draftLine(draftItems(d)), 'No unsaved changes')
})

test('Automatic on a linked part starts from the group’s lamps', () => {
  const linked = part(CH2, 3, { lamps: [{ virtual_lamp_id: 4, mark: 'written' }, { virtual_lamp_id: 9, mark: 'leaving' }] })
  const d = chooseAuto(EMPTY_DRAFT, k2(0), linked)
  assert.equal(partShown(d, k2(0), linked).auto, true)
  assert.deepEqual(lampsShown(d, k2(0), linked), [4])
  const back = editPart(d, k2(0), linked, { local: 3, auto: false })
  assert.deepEqual(Object.keys(back.lamps), [], 'going back to the linked group drops the lamp edit')
})

test('a read that caught up drops the edit; an unread node keeps it; others stay', () => {
  const all = [part(CH2, 3)]
  let d = editName(EMPTY_DRAFT, 'channel', CH2, 'Corridor east')
  d = editPart(d, k5(0), null, { local: 7 })
  d = editPart(d, k5(2), null, { local: 1 })
  const v = view(all, [], [2])
  v.records.channel = [{ ...CH2, name: 'Corridor east', revision: 2 }, CH5]
  const kept = draftOnRead(d, v)
  assert.deepEqual(Object.keys(kept.names), [])
  assert.deepEqual(Object.keys(kept.parts).sort(), [k5(0), k5(2)].sort())
})

test('a deleted record takes its draft with it, on every node', () => {
  let d = editName(EMPTY_DRAFT, 'channel', CH5, 'Hall 2')
  d = editLamps(chooseAuto(d, k5(1), null), k5(1), null, () => [3])
  const v = view()
  v.records.channel = [CH2]
  assert.equal(draftItems(draftOnRead(d, v)).length, 0)
  assert.equal(draftItems(dropRecord(d, recordKey('channel', CH5))).length, 0)
})

test('a pending Automatic part leaves once the node shows a taken part; pending lamps once they match', () => {
  const auto = { ...EMPTY_DRAFT, pending: { names: {}, parts: { [k2(1)]: { local: null, auto: true, send: true, accept: true } }, lamps: { [k2(1)]: [4, 6] } } }
  assert.deepEqual(Object.keys(draftOnRead(auto, view([])).pending.parts), [k2(1)], 'not yet taken: still pending')
  const half = draftOnRead(auto, view([taken(CH2, 9, [4], { node: 1 })]))
  assert.deepEqual(Object.keys(half.pending.parts), [])
  assert.deepEqual(Object.keys(half.pending.lamps), [k2(1)], 'composition differs: the lamps stay pending')
  const done = draftOnRead(auto, view([taken(CH2, 9, [4, 6], { node: 1 })]))
  assert.deepEqual(Object.keys(done.pending.lamps), [])
})

test('dropPart clears one node’s part and lamps, edits and pending alike', () => {
  let d = editLamps(chooseAuto(EMPTY_DRAFT, k2(1), null), k2(1), null, () => [3])
  d = editPart(d, k2(0), null, { local: 4 })
  const out = dropPart(d, k2(1))
  assert.deepEqual(Object.keys(out.parts), [k2(0)])
  assert.deepEqual(Object.keys(out.lamps), [])
})

test('a group the draft frees can be chosen by another record on the same node only', () => {
  const all = [part(CH2, 3)]
  const d = editPart(EMPTY_DRAFT, k2(0), nodePartOf(CH2, all, 0), { local: null })
  assert.equal(holderOf('channel', 3, all, d, k5(0), 0), null)
  const twice = editPart(d, k5(0), null, { local: 3 })
  assert.deepEqual(holderOf('channel', 3, all, twice, k2(0), 0), { label: 'CH5', drafted: true })
  assert.equal(holderOf('channel', 3, all, twice, k2(1), 1), null, 'node 1 has its own G3')
})

test('the part options offer Automatic for a channel, Not in only without a part, and name holders', () => {
  const gone = rec(0, { birth_mark: { generation: 1, nonce: 7 } })
  const all = [part(gone, 7, { link: 'orphan' })]
  const opts = (hasPart: boolean) =>
    localOptions({ kind: 'channel', locals: [{ id: 7, name: '', members: null }, { id: 8, name: 'Desk', members: 2 }], parts: all, draft: EMPTY_DRAFT, key: k2(0), node: 0, hasPart }).map((o) => o.label)
  assert.deepEqual(opts(false), ['Not in this channel', 'Automatic · a free group', 'G7 · part of CH0 · left over', 'G8 · Desk · 2 lamps'])
  assert.deepEqual(opts(true).slice(0, 1), ['Automatic · a free group'])
  const scene = localOptions({ kind: 'scene', locals: [], parts: [], draft: EMPTY_DRAFT, key: '', node: 0, hasPart: false })
  assert.deepEqual(scene.map((o) => o.label), ['Not in this scene'])
})

test('a number in another node’s block is accepted with its home; only a silent home refuses', () => {
  assert.deepEqual(parseRecordNumber('channel', '20', 0), { ok: true, number: 20, home: 1 })
  assert.equal(elsewhereText('channel', 20, 0), 'CH20 is in the block of node 1: it is created there, through this node')
  assert.equal(elsewhereText('channel', 3, 0), null)
  const silent = parseRecordNumber('channel', 'CH20', 0, (n) => n === 1)
  assert.equal(silent.ok, false)
  assert.match(silent.ok ? '' : silent.text, /node 1, which is silent/)
  assert.deepEqual(parseRecordNumber('scene', '', 2), { ok: true, number: null, home: 2 })
  assert.equal(parseRecordNumber('channel', '128', 0).ok, false)
  assert.equal(parseRecordNumber('channel', '1.5', 0).ok, false)
})

test('a record of another node is renamed and deleted through this node; only a stale home points there', () => {
  assert.deepEqual(homeName('channel', CH2), { editable: true, text: 'kept on this node, the home of CH2', openNode: null })
  assert.equal(homeCell(CH2), 'this node')
  assert.deepEqual(homeName('channel', CH20), {
    editable: true,
    text: 'kept on node 1, the home of CH20: renamed and deleted through this node',
    openNode: null,
  })
  assert.equal(homeCell(CH20), 'node 1')
  const stale = rec(37, { source: 'stale', home_node: 2 })
  assert.deepEqual(homeName('channel', stale), {
    editable: false,
    text: 'kept on node 2 · cannot be renamed or deleted until node 2 answers',
    openNode: 2,
  })
  const copy = rec(21, { source: 'copy', home_node: 1 })
  assert.equal(homeName('channel', copy).editable, false)
})

test('on the standby a read empties the draft', () => {
  const d = editName(EMPTY_DRAFT, 'channel', CH2, 'Corridor east')
  assert.equal(draftOnRead(d, view(), true), EMPTY_DRAFT)
  assert.notEqual(draftOnRead(d, view(), false), EMPTY_DRAFT)
})

test('a name being typed keeps its trailing space', () => {
  const d = editName(EMPTY_DRAFT, 'channel', CH5, 'Hall ')
  assert.equal(d.names[recordKey('channel', CH5)]?.name, 'Hall ')
  assert.equal(draftOnRead(d, view()).names[recordKey('channel', CH5)]?.name, 'Hall ')
})

test('the name edit keeps the revision read when it began', () => {
  let d = editName(EMPTY_DRAFT, 'channel', CH2, 'A')
  d = editName(d, 'channel', { ...CH2, revision: 9 }, 'AB')
  assert.equal(d.names[recordKey('channel', CH2)].revision, 1)
})

test('a linked channel part says its lamps are written into its own group, and what Automatic does instead', () => {
  const note = partNote('channel', 2, { local: 3, auto: false, send: true, accept: true }, true)
  assert.match(note ?? '', /G3 is linked as it is/)
  assert.match(note ?? '', /its lamps are edited here, written into G3 itself/)
  assert.match(note ?? '', /Automatic instead unlinks G3, which stays an ordinary group with its lamps/)
  assert.equal(partNote('channel', 2, { local: 3, auto: false, send: true, accept: true }, false), null)
})

test('own channels: group N becomes 16·node + N; existing linked, taken skipped', () => {
  const ch17 = rec(17, { home_node: 1 })
  const ch22 = rec(22, { home_node: 1 })
  const ch18 = rec(18, { home_node: 1 })
  const own = [part(ch18, 2), part(ch22, 8)]
  const locals = [
    { id: 1, name: 'Kitchen', members: 3 },
    { id: 2, name: 'Desk', members: 2 },
    { id: 4, name: '', members: 1 },
    { id: 6, name: 'Bath', members: 2 },
  ]
  const plan = presetPlan('channel', 'own', locals, [ch17, ch18, ch22], own, 1)
  assert.deepEqual(
    plan.map((r) => [r.action, r.number, r.text]),
    [
      ['link', 17, 'CH17 exists: link G1 to it'],
      ['skip', 18, 'skipped: G2 is the part of CH18'],
      ['create', 20, 'create CH20 and link G4'],
      ['skip', 22, 'skipped: CH22 already has G8 of this node'],
    ],
  )
})

test('same numbers: only node 0 creates the missing records', () => {
  const locals = [{ id: 2, name: 'Hall', members: 1 }, { id: 7, name: '', members: 1 }]
  const onOne = presetPlan('channel', 'same', locals, [CH2], [], 1)
  assert.deepEqual(
    onOne.map((r) => [r.action, r.text]),
    [
      ['link', 'CH2 exists: link G2 to it'],
      ['skip', 'CH7 does not exist; only node 0 creates channels 0–15'],
    ],
  )
  const onZero = presetPlan('scene', 'same', [{ id: 7, name: 'Off', members: 0 }], [], [], 0)
  assert.deepEqual(onZero.map((r) => r.text), ['create CS7 “Off” and link S7'])
})

test('a preset leaves a switch without lamps alone', () => {
  const [row] = presetPlan('channel', 'same', [{ id: 2, name: 'B', members: 1 }], [{ ...CH2, kind: 'switch' }], [], 0)
  assert.deepEqual([row.action, row.text], ['skip', 'skipped: CH2 is a switch without lamps'])
})

test('a preset reports per group and links the record the controller created', async () => {
  const plan = presetPlan('channel', 'same', [{ id: 1, name: 'A', members: 1 }, { id: 2, name: 'B', members: 1 }], [CH2], [], 0)
  const created = rec(1, { birth_mark: { generation: 3, nonce: 42 } })
  const linked: unknown[] = []
  let tries = 0
  const out = await runPreset('channel', plan, [CH2], {
    create: async () => {
      tries += 1
      if (tries === 1) throw Object.assign(new Error('cluster_nonce_taken'), { status: 409, code: 'conflict' })
      return created
    },
    link: async (_k, local, body) => {
      linked.push([local, body.record])
      if (local === 2) throw new Error('refused here')
    },
    refusal: (e) => (e as Error).message,
  })
  assert.equal(tries, 2)
  assert.deepEqual(linked[0], [1, { number: 1, birth_mark: { generation: 3, nonce: 42 } }])
  assert.deepEqual(
    out.map((o) => [o.state, o.text]),
    [
      ['done', 'created CH1 · G1 linked to CH1'],
      ['refused', 'refused here'],
    ],
  )
})

test('left-over parts are listed and named', () => {
  const gone = rec(0, { birth_mark: { generation: 1, nonce: 7 } })
  const own = [part(CH2, 3), part(gone, 7, { link: 'orphan' })]
  const orphans = orphansOf(own)
  assert.equal(orphans.length, 1)
  assert.equal(orphanName('channel', orphans[0], [CH2]), 'deleted channel')
  assert.equal(orphanName('channel', orphans[0], [rec(0)]), 'an earlier CH0')
})

test('nodes, silent nodes and nodes that ignore commands are read from parts', () => {
  const parts = [
    part(CH5, 1, { node: 0 }),
    part(CH5, 6, { node: 1, accept: false, source: 'cached' }),
    part(CH5, 2, { node: 2, accept: true, source: 'stale' }),
    part(CH5, 3, { node: 3, link: 'orphan' }),
  ]
  assert.deepEqual(nodesTakingPart(5, parts), [
    { node: 0, silent: false },
    { node: 1, silent: false },
    { node: 2, silent: true },
  ])
  assert.deepEqual(ignoringNodes(5, parts, 0), [1])
  const scenes = [scenePart(CS0, 2, { node: 1 }), scenePart(CS0, 1)]
  assert.equal(recallsOn('scene', 0, scenes), 'N0 S1 · N1 S2')
})

test('the level body names the level, and 0 is Off', () => {
  assert.deepEqual(levelBody(0), { power: 'off' })
  assert.deepEqual(levelBody(128), { power: 'on', level: 128 })
  assert.deepEqual(levelBody(999), { power: 'on', level: 254 })
})

test('the two-press keys of Delete and Finish delete arm only on a second press of the same key', () => {
  const del = deleteKey('channel', CH2)
  const fin = finishKey('channel', part(rec(0, { birth_mark: { generation: 1, nonce: 7 } }), 7, { link: 'orphan' }))
  assert.equal(del, `del:${recordKey('channel', CH2)}`)
  assert.equal(fin, 'fin:channel:0:7')
  const first = nextTap<string>(null, del)
  assert.deepEqual(first, { armed: del, act: false })
  assert.deepEqual(nextTap<string>(first.armed, fin), { armed: fin, act: false })
  assert.deepEqual(nextTap<string>(first.armed, del), { armed: null, act: true })
  assert.notEqual(deleteKey('channel', CH2), deleteKey('scene', CS0))
})

test('nodes whose parts could not be read are named, not drawn as empty', () => {
  assert.equal(unreadText([2]), 'node 2 not read')
  assert.equal(unreadText([1, 3]), 'nodes 1, 3 not read')
  assert.equal(unreadText([], true), 'other nodes not read')
  assert.equal(unreadText([2], true), 'node 2 not read · other nodes not read')
})

test('a part whose home node is not heard is listed apart, holds its group, and is unlinked, not finished', () => {
  const far = rec(40, { home_node: 2 })
  const own = [part(far, 8, { link: 'unknown' }), part(CH2, 3)]
  assert.deepEqual(orphansOf(own).map((p) => p.record.number), [40])
  assert.deepEqual(orphansOf(own, [CH2, far]), [], 'a record listed from the copy keeps its own row')
  assert.equal(orphanName('channel', own[0], [CH2, CH5]), 'channel not heard yet')
  assert.deepEqual(strayFace(own[0]), { chip: 'home node 2 not heard', act: 'Unlink' })
  assert.deepEqual(strayFace(part(CH2, 7, { link: 'orphan' })), { chip: 'left over', act: 'Finish delete' })
  assert.deepEqual(holderOf('channel', 8, own, EMPTY_DRAFT, partKey('channel', CH5, 0), 0), { label: 'CH40 · not heard', drafted: false })
})
