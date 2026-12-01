import assert from 'node:assert/strict'
import test from 'node:test'

import {
  addToChannel,
  draftedTakes,
  freeGroups,
  freeText,
  lampChips,
  offered,
  pickMatches,
  pickRows,
} from '../src/screens/cluster-editor-view.js'
import { EMPTY_DRAFT, chooseAuto, editPart, lampsShown, nodePartOf, partKey, partShown } from '../src/screens/cluster-records.js'
import { CH2, CH5, lamp, part, taken } from './cluster-fixtures.js'

const k2 = (node: number) => partKey('channel', CH2, node)
const names = (n: number) => (n === 5 ? 'Hall' : '')

test('Add lamps shows a neighbour lamp that is not a cluster lamp and does not offer it, unless it is already in', () => {
  const lamps = [lamp(1, 4), lamp(1, 5, { shared: true }), lamp(1, 6, { shared: false }), lamp(0, 7, { shared: false })]
  const rows = pickRows(lamps, 2, [4], names)
  assert.deepEqual(rows.map((r) => [r.id, r.state, offered(r)]), [
    [4, 'in', false],
    [5, 'free', true],
    [6, 'not_shared', false],
    [7, 'free', true],
  ])
  assert.match(rows[2].also, /not a cluster lamp of node 1/)
  const kept = pickRows([lamp(1, 6, { shared: false })], 2, [6], names)
  assert.deepEqual(kept.map((r) => r.state), ['in'])
})

test('Add lamps lists lamps in the channel, in another channel, free and unbound', () => {
  const lamps = [
    lamp(1, 4),
    lamp(1, 2, { channels: [{ number: 5, group: 7, mark: 'written' }] }),
    lamp(1, 3, { bound: false }),
    lamp(1, 1),
    lamp(1, 9, { cluster_address: { node: 1, adapter: 1, lamp: 9 } }),
  ]
  const rows = pickRows(lamps, 2, [4], names)
  assert.deepEqual(rows.map((r) => [r.id, r.state]), [[1, 'free'], [2, 'other'], [3, 'unbound'], [4, 'in']])
  assert.equal(rows[1].also, 'also CH5 Hall · costs node 1 one more group')
  assert.match(rows[2].also, /not bound to a device on node 1/)
  assert.ok(pickMatches(rows[1], 'lamp 2'))
  assert.ok(!pickMatches(rows[1], 'kitchen'))
})

test('free groups count the drafted Automatic parts; an unread map is named', () => {
  const map = { node: 1, source: 'cached' as never, adapters: [{ adapter_id: 0, occupied: [0, 1, 2], names: [] }] }
  let d = chooseAuto(EMPTY_DRAFT, k2(1), null)
  d = chooseAuto(d, partKey('channel', CH5, 1), null)
  const drafted = draftedTakes(d, 1, [], [CH2, CH5])
  assert.equal(drafted, 2)
  assert.equal(freeText(1, freeGroups(map, drafted)), '11 of 16 groups free on node 1')
  assert.equal(freeText(1, freeGroups(null, 0)), "node 1's free groups not read")
  assert.equal(draftedTakes(d, 1, [taken(CH2, 4, [1], { node: 1 })], [CH2, CH5]), 1, 'an existing taken part costs nothing new')
})

test('Add to channel puts lamps in the draft per node, Automatic where there is no part, and says what it skipped', () => {
  const linked = part(CH2, 6, { node: 2, lamps: [{ virtual_lamp_id: 4, mark: 'written' }] })
  const parts = [taken(CH2, 3, [1], { node: 0 }), linked]
  const lamps = [lamp(0, 1), lamp(0, 2), lamp(1, 5), lamp(2, 7), lamp(3, 8), lamp(1, 6, { bound: false })]
  const out = addToChannel(EMPTY_DRAFT, lamps, { rec: CH2, parts, silent: (n) => n === 3 })
  assert.equal(out.added.length, 3)
  assert.deepEqual(lampsShown(out.draft, k2(0), nodePartOf(CH2, parts, 0)), [1, 2])
  assert.equal(partShown(out.draft, k2(1), null).auto, true)
  assert.deepEqual(lampsShown(out.draft, k2(1), null), [5])
  assert.equal(partShown(out.draft, k2(2), linked).auto, false, 'a linked part stays linked')
  assert.deepEqual(lampsShown(out.draft, k2(2), linked), [4, 7], "the linked group's own lamps and the new one")
  assert.equal(out.skipped.length, 3)
  assert.ok(out.skipped.some((s) => /already in CH2/.test(s)))
  assert.ok(out.skipped.some((s) => /node 3 is silent/.test(s)))
  assert.ok(out.skipped.some((s) => /not bound/.test(s)))
})

test('Add to channel onto a group chosen in the draft is skipped, not turned Automatic', () => {
  const d = editPart(EMPTY_DRAFT, k2(1), null, { local: 4 })
  const out = addToChannel(d, [lamp(1, 5)], { rec: CH2, parts: [], silent: () => false })
  assert.equal(out.added.length, 0)
  assert.match(out.skipped[0], /a group chosen in this draft/)
})

test('chips show written, waiting and leaving from the node, and the draft’s adds and removes', () => {
  const server = taken(CH2, 3, [1, 2], {
    lamps: [
      { virtual_lamp_id: 1, mark: 'written' },
      { virtual_lamp_id: 2, mark: 'waiting' },
      { virtual_lamp_id: 3, mark: 'leaving' },
    ],
  })
  assert.deepEqual(lampChips(server, [1, 2], false).map((c) => `${c.id}:${c.mark}`), ['1:written', '2:waiting', '3:leaving'])
  assert.deepEqual(lampChips(server, [2, 4], false).map((c) => `${c.id}:${c.mark}`), ['1:remove', '2:waiting', '3:leaving', '4:add'])
  const linked = part(CH2, 3, { lamps: [{ virtual_lamp_id: 1, mark: 'written' }] })
  assert.deepEqual(lampChips(linked, [1, 5], true).map((c) => `${c.id}:${c.mark}`), ['1:add', '5:add'], 'Automatic on a linked group writes all of them anew')
})
