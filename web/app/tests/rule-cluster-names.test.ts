import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterInputDeviceInstances, ClusterInputInstance, ClusterLamp } from '../src/api/types.js'
import {
  addressHints,
  type ClusterNames,
  clusterRefs,
  hintText,
  infoMoved,
  lampNamesMoved,
  nameOf,
  type NodeNames,
  referencedNodes,
  targetOf,
  unreadOf,
  wantsRecords,
} from '../src/rule-cluster-names.js'
import { ruleSkeleton } from '../src/rule-handoff.js'
import { NEWLINE } from '../src/rule-lexis.js'
import { nodeGroup } from '../src/screens/cluster-inputs-view.js'
import { CH2, CS0, lamp } from './cluster-fixtures.js'

const instance = (n: number): ClusterInputInstance => ({
  instance_number: n,
  instance_type: 1,
  instance_type_name: 'push_button',
  instance_groups: [null],
  runtime: { last_event: null, last_event_info: null, input_value: null, age_ms: null },
})

const device = (short: number, name: string | null, instances: number[]): ClusterInputDeviceInstances => ({
  node: 1,
  source: 'cached',
  adapter_id: 0,
  short_address: short,
  name,
  present: true,
  instance_count: instances.length,
  ha_entity: true,
  instances: instances.map(instance),
})

const read = <T>(items: T[]): NodeNames<T> => ({ kind: 'read', items })

function names(over: Partial<ClusterNames> = {}): ClusterNames {
  return {
    channels: [CH2],
    scenes: [CS0],
    lamps: new Map([[1, read<ClusterLamp>([lamp(1, 6, { name: 'Кухня.Стол' })])]]),
    inputs: new Map([[1, read([device(3, 'Hall panel', [0, 1])])]]),
    ...over,
  }
}

test('the four cluster forms are read with their numbers, adapter and named slots', () => {
  assert.deepEqual(targetOf('channel', '3'), { kind: 'channel', number: 3 })
  assert.deepEqual(targetOf('scene', ' 0 '), { kind: 'scene', number: 0 })
  assert.deepEqual(targetOf('lamp', '1, 6'), { kind: 'lamp', node: 1, lamp: 6, adapter: 0 })
  assert.deepEqual(targetOf('lamp', '1,6, adapter = 2'), { kind: 'lamp', node: 1, lamp: 6, adapter: 2 })
  assert.deepEqual(targetOf('input', '1, 3, 0'), { kind: 'input', node: 1, device: 3, instance: 0, adapter: 0 })
  assert.deepEqual(targetOf('input', '1, dev=3, inst=2, adapter=1'), { kind: 'input', node: 1, device: 3, instance: 2, adapter: 1 })
  assert.deepEqual(targetOf('input', '1, 3, inst=2'), { kind: 'input', node: 1, device: 3, instance: 2, adapter: 0 })
})

test('a form the compiler refuses or that names no single target is not an address', () => {
  assert.equal(targetOf('lamp', '1'), null)
  assert.equal(targetOf('lamp', '1, 6, 7'), null)
  assert.equal(targetOf('lamp', 'adapter=1, 1, 6'), null)
  assert.equal(targetOf('lamp', '1, 6, adapter=1, adapter=2'), null)
  assert.equal(targetOf('lamp', '1, "Desk"'), null)
  assert.equal(targetOf('lamp', '1.6'), null)
  assert.equal(targetOf('channel', '3, adapter=1'), null)
  assert.equal(targetOf('input', '1, group=2'), null)
  assert.equal(targetOf('input', '1, 3, 0, type=occupancy'), null)
  assert.equal(targetOf('input', '1, 3, dev=4, inst=0'), null)
  assert.equal(targetOf('relay', '1'), null)
})

test('a number outside the compiler’s ranges is not an address', () => {
  assert.equal(targetOf('lamp', '8, 0'), null)
  assert.equal(targetOf('lamp', '7, 64'), null)
  assert.equal(targetOf('lamp', '7, 63, adapter=8'), null)
  assert.ok(targetOf('lamp', '7, 63, adapter=7'))
  assert.equal(targetOf('channel', '128'), null)
  assert.ok(targetOf('scene', '127'))
  assert.equal(targetOf('input', '1, 64, 0'), null)
  assert.equal(targetOf('input', '1, 63, 32'), null)
  assert.ok(targetOf('input', '7, 63, 31'))
})

test('an address is found in code only, never inside a string or a comment', () => {
  const source = [
    'rule "cluster.lamp(1, 6)" {',
    '  when cluster.lamp(1, 6) turns on  # Кухня.Стол',
    '  do log("cluster.channel(2)")  # see cluster.channel(2)',
    '  # cluster.scene(0)',
    '}',
  ].join('\n')
  const refs = clusterRefs(source)
  assert.deepEqual(
    refs.map((r) => [r.row, r.from, r.to, r.target.kind, r.comment]),
    [[1, 7, 25, 'lamp', 'Кухня.Стол']],
  )
})

test('a trailing comment names the address only when its line holds exactly one', () => {
  const two = clusterRefs('  when cluster.lamp(1, 6) turns on and cluster.channel(2) is any_on  # Desk')
  assert.deepEqual(two.map((r) => r.comment), [null, null])
  assert.equal(clusterRefs('  when cluster.lamp(1, 6) turns on  #   ')[0].comment, null)
  assert.equal(clusterRefs('  when cluster.lamp(1, 6) turns on  #  Desk   #2  ')[0].comment, 'Desk #2')
  assert.equal(clusterRefs('  when cluster . lamp ( 1 , 6 ) turns on')[0].target.kind, 'lamp')
  assert.equal(clusterRefs('  when xcluster.lamp(1, 6) turns on').length, 0)
})

test('each target takes its name from what the cache holds', () => {
  assert.deepEqual(nameOf(names(), { kind: 'channel', number: 2 }), { kind: 'named', name: 'Corridor' })
  assert.deepEqual(nameOf(names(), { kind: 'scene', number: 0 }), { kind: 'named', name: 'Evening' })
  assert.deepEqual(nameOf(names(), { kind: 'lamp', node: 1, lamp: 6, adapter: 0 }), { kind: 'named', name: 'Кухня.Стол' })
  assert.deepEqual(nameOf(names(), { kind: 'input', node: 1, device: 3, instance: 1, adapter: 0 }), { kind: 'named', name: 'Hall panel' })
})

test('a target the cache does not know says so, and an unread one is not called absent', () => {
  assert.deepEqual(nameOf(names(), { kind: 'channel', number: 9 }), { kind: 'absent', text: 'no channel 9 in the cluster' })
  assert.deepEqual(nameOf(names(), { kind: 'lamp', node: 1, lamp: 7, adapter: 1 }), { kind: 'absent', text: 'node 1 has no lamp 7 on adapter 1' })
  assert.equal(nameOf(names(), { kind: 'input', node: 1, device: 3, instance: 4, adapter: 0 }).kind, 'absent')
  assert.equal(nameOf(names({ inputs: new Map([[1, read([device(3, null, [0])])]]) }), { kind: 'input', node: 1, device: 3, instance: 0, adapter: 0 }).kind, 'absent')
  assert.deepEqual(nameOf(names(), { kind: 'lamp', node: 2, lamp: 0, adapter: 0 }), { kind: 'unread', text: 'node 2 is not read yet' })
  const failed = names({ lamps: new Map([[1, { kind: 'failed', items: [] }]]) })
  assert.deepEqual(nameOf(failed, { kind: 'lamp', node: 1, lamp: 6, adapter: 0 }), { kind: 'unread', text: 'node 1 could not be read' })
  assert.equal(nameOf(names({ channels: null }), { kind: 'channel', number: 2 }).kind, 'unread')
  assert.equal(nameOf(null, { kind: 'scene', number: 0 }).kind, 'unread')
  assert.deepEqual(nameOf(names({ scenes: 'failed' }), { kind: 'scene', number: 0 }), { kind: 'unread', text: "the cluster's scenes could not be read" })
  const gone = names({ lamps: new Map([[5, { kind: 'absent', items: [] }]]) })
  assert.deepEqual(nameOf(gone, { kind: 'lamp', node: 5, lamp: 0, adapter: 0 }), { kind: 'absent', text: 'node 5 is not in the cluster' })
})

test('a target without a name is never a stale hint', () => {
  const blank = names({ lamps: new Map([[1, read([lamp(1, 6, { name: ' ' })])]]), channels: [{ ...CH2, name: '' }] })
  assert.deepEqual(nameOf(blank, { kind: 'lamp', node: 1, lamp: 6, adapter: 0 }), { kind: 'absent', text: 'lamp 6 on node 1 has no name' })
  const hints = addressHints('when cluster.lamp(1, 6) turns on  # Desk\nwhen cluster.channel(2) becomes any_on  # Hall', blank)
  assert.deepEqual(hints.map((h) => [h.lookup.kind, h.stale]), [['absent', false], ['absent', false]])
})

test('the cache rereads a node it never read or failed to read, not one it holds', () => {
  const held = names({ lamps: new Map([[1, read<ClusterLamp>([])], [2, { kind: 'failed', items: [] }]]), channels: 'failed' })
  assert.deepEqual(unreadOf(held, { lamps: [1, 2, 3], inputs: [1, 4], records: true }), { lamps: [2, 3], inputs: [4], records: true })
  assert.equal(unreadOf(names(), { lamps: [], inputs: [], records: true }).records, false)
  assert.equal(unreadOf({ ...names(), scenes: 'failed' }, { lamps: [], inputs: [], records: true }).records, true)
})

test('only a known name that differs from the comment is a stale hint', () => {
  const source = [
    'when cluster.lamp(1, 6) turns on  # Кухня.Стол',
    'when cluster.channel(2) becomes any_on  # Hallway',
    'when cluster.channel(9) becomes any_on  # Ghost',
    'when cluster.scene(0) recalled',
  ].join('\n')
  const hints = addressHints(source, names())
  assert.deepEqual(hints.map((h) => h.stale), [false, true, false, false])
  assert.equal(hintText(hints[0]), 'Кухня.Стол')
  assert.equal(hintText(hints[1]), 'Corridor — now; the comment says “Hallway”. The rule runs by number.')
  assert.equal(hintText(hints[2]), 'Not known: no channel 9 in the cluster.')
  assert.equal(hintText(hints[3]), 'Evening')
  assert.equal(addressHints(source, null).some((h) => h.stale), false)
})

test('a rename on the neighbour turns a fresh skeleton stale', () => {
  const skeleton = ruleSkeleton({ kind: 'lamp', node: 1, lamp: 6, adapter: 0 }, 'Кухня.Стол')
  assert.equal(addressHints(skeleton, names())[0].stale, false)
  const renamed = names({ lamps: new Map([[1, read([lamp(1, 6, { name: 'Кухня.Остров' })])]]) })
  assert.equal(addressHints(skeleton, renamed)[0].stale, true)
})

test('the skeleton of an input row names it with the field the cache compares', () => {
  const data = { node: 1, source: 'cached' as const, set: 3, age_ms: 0, device_count: 1, owner: null, devices: [device(3, '  Hall   panel ', [0])] }
  const ctx = { me: 0, share: true, status: null, live: new Map(), now: 0 }
  const row = nodeGroup(1, { kind: 'read', data, at: 0 }, ctx).rows[0]
  assert.ok(row.target)
  const skeleton = ruleSkeleton(row.target, row.name ?? '')
  assert.match(skeleton, /when cluster\.input\(1, 3, 0\) is short_press {2}# Hall panel\n/)
  const hints = addressHints(skeleton, names({ inputs: new Map([[1, read(data.devices)]]) }))
  assert.deepEqual(hints.map((h) => [h.lookup.kind, h.stale]), [['named', false]])
})

test('the cache reads only the nodes and kinds the document names', () => {
  const refs = clusterRefs('cluster.lamp(2, 0)\ncluster.lamp(1, 0)\ncluster.input(2, 3, 0)\ncluster.lamp(2, 4)')
  assert.deepEqual(referencedNodes(refs, 'lamp'), [1, 2])
  assert.deepEqual(referencedNodes(refs, 'input'), [2])
  assert.equal(wantsRecords(refs), false)
  assert.equal(wantsRecords(clusterRefs('cluster.scene(1)')), true)
})

test('a frame moves names only when a node’s info changed, not its state', () => {
  const node = { node: 1, source: 'cached' as const, lamps: 2, state_set: 4, info_set: 7, age_ms: 0, sequence_gaps: 0 }
  assert.deepEqual(lampNamesMoved(null, [node]), [1])
  assert.deepEqual(lampNamesMoved([node], [{ ...node, state_set: 5 }]), [])
  assert.deepEqual(lampNamesMoved([node], [{ ...node, info_set: 8 }]), [1])
  const info = { node: 1, source: 'cached' as const, set: 3, age_ms: 0, channels: 2, scenes: 1, channel_parts: 0, scene_parts: 0, skipped: 0 }
  assert.equal(infoMoved([info], [{ ...info, age_ms: 900 }]), false)
  assert.equal(infoMoved([info], [{ ...info, set: 4 }]), true)
  assert.equal(infoMoved(null, [info]), true)
})

test('a reading word after a channel number keeps the address; a local group is no cluster target', () => {
  assert.deepEqual(targetOf('channel', '3, reachable'), { kind: 'channel', number: 3 })
  assert.deepEqual(targetOf('channel', '3, cluster'), { kind: 'channel', number: 3 })
  assert.equal(targetOf('channel', '3, local'), null)
  assert.equal(targetOf('channel', 'reachable, 3'), null)
  assert.equal(targetOf('channel', '3, reachable, cluster'), null)
  assert.equal(targetOf('lamp', '1, 6, reachable'), null)
  assert.equal(targetOf('scene', '1, reachable'), null)
  const refs = clusterRefs('when group(2, local) becomes any_on\nif cluster.channel(3, reachable) all_off  # Вечер')
  assert.deepEqual(refs.map((r) => [r.row, r.target, r.comment]), [[1, { kind: 'channel', number: 3 }, 'Вечер']])
})

test('the lowest numbers of every slot are addresses too', () => {
  assert.deepEqual(targetOf('lamp', '0, 0'), { kind: 'lamp', node: 0, lamp: 0, adapter: 0 })
  assert.deepEqual(targetOf('lamp', '0, 0, adapter=0'), { kind: 'lamp', node: 0, lamp: 0, adapter: 0 })
  assert.deepEqual(targetOf('input', '0, 0, 0'), { kind: 'input', node: 0, device: 0, instance: 0, adapter: 0 })
  assert.deepEqual(targetOf('channel', '0'), { kind: 'channel', number: 0 })
})

test('a name with a carriage return or a line separator stays on its line in the comment', () => {
  for (const name of ['Кухня\r.Стол', 'Кухня\u2028.Стол', 'Кухня\u2029.Стол']) {
    const skeleton = ruleSkeleton({ kind: 'lamp', node: 1, lamp: 6, adapter: 0 }, name)
    assert.ok(!/[\r\u2028\u2029]/.test(skeleton), JSON.stringify(skeleton))
    const lines = skeleton.split(NEWLINE)
    const refs = clusterRefs(skeleton)
    assert.equal(refs.length, 1)
    assert.equal(refs[0].comment, 'Кухня .Стол')
    assert.ok(lines[refs[0].row].includes('# Кухня .Стол'))
  }
})
