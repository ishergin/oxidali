import assert from 'node:assert/strict'
import test from 'node:test'

import type {
  ClusterLamp,
  ClusterLampsNode,
  ClusterNodePart,
  ClusterRecordItem,
  ClusterStatus,
  RuntimeState,
  TargetStateRequest,
} from '../src/api/types.js'
import {
  type GroupCtx,
  type LampsRead,
  type Pick,
  LAMPS_NOT_READ,
  LAMPS_PENDING,
  NO_CHANGE_MS,
  NO_LAMP_ANNOUNCED,
  filterLampGroups,
  followOf,
  lampAddress,
  lampGroup,
  lampNodes,
  lampTotals,
  lampView,
  levelTarget,
  movedLampNodes,
  noChangeText,
  nodeLampsHref,
  openNodeText,
  refusedOutcome,
  runSelection,
  sendLamp,
  skipWhy,
} from '../src/screens/cluster-lamps-view.js'
import { NO_REFRESH, addRefresh, withRefresh } from '../src/screens/cluster-state-refresh.js'
import { refusalOf } from '../src/screens/cluster-view.js'
import { own } from './cluster-fixtures.js'

const ME = 0
const READ_AT = 50_000

const runtime = (over: Partial<RuntimeState> = {}): RuntimeState => ({
  power: 'on',
  level: 200,
  color_mode: 'brightness',
  color_temperature_kelvin: null,
  xy: null,
  rgb: null,
  status: null,
  failure_status: null,
  value_source: 'poller',
  last_seen_ms: null,
  last_dapc_source: null,
  error: null,
  ...over,
})

const lamp = (node: number, id: number, over: Partial<ClusterLamp> = {}, state: Partial<RuntimeState> = {}): ClusterLamp => ({
  adapter_id: 0,
  virtual_lamp_id: id,
  channels: [],
  name: `Lamp ${id}`,
  device_type_effective: 'dt6',
  device_type_source: 'discovered',
  color_mode_effective: 'brightness',
  color_mode_source: 'discovered',
  ha_entity_enabled: true,
  state: runtime(state),
  capabilities: { brightness: true, cct: false, xy: false, rgb: false, rgbwaf: false, scenes: true, groups: true },
  cluster_address: { node, adapter: 0, lamp: id },
  source: node === ME ? 'own' : 'cached',
  bound: true,
  observation_age_ms: 2000,
  home_assistant: null,
  shared: true,
  ...over,
})

const status = (nodes: [number, boolean][]): ClusterStatus => ({
  own: own({ node_number: ME, wire: 0, board: 'dali-3fa2c1', boot_epoch: 1, wire_owner: null }),
  nodes: nodes.map(([n, heard]) => ({
    node: n,
    board: `dali-${n}`,
    address: `10.0.0.${n}`,
    installation: 'x',
    wire: n,
    wire_protection: true,
    home_assistant_face: null,
    accepts_lamps: null,
    shares_inputs: null,
    heard,
    age_ms: 240_000,
    sequence_gaps: 0,
    split: false,
  })),
  ignored: [],
})

const summaryRow = (node: number, over: Partial<ClusterLampsNode> = {}): ClusterLampsNode => ({
  node,
  source: 'cached',
  lamps: 2,
  state_set: 4,
  info_set: 2,
  age_ms: 3000,
  sequence_gaps: 0,
  ...over,
})

const ctx = (over: Partial<GroupCtx> = {}): GroupCtx => ({
  me: ME,
  readOnly: false,
  status: status([[1, true]]),
  summary: [summaryRow(1)],
  summaryAt: READ_AT,
  now: READ_AT,
  ...over,
})

const read = (node: number, lamps: ClusterLamp[], source: ClusterLamp['source'] = 'cached'): LampsRead => ({
  kind: 'read',
  data: { node, source, lamps },
  at: READ_AT,
})

const view = (l: ClusterLamp, silent = false, readOnly = false) =>
  lampView(l, { me: ME, readOnly, silent, readAt: READ_AT, now: READ_AT })

test('a lamp address names its node and lamp, and an adapter other than 0', () => {
  assert.equal(lampAddress(1, 0, 6), 'N1·VL6')
  assert.equal(lampAddress(1, 2, 6), 'N1·A2·VL6')
})

test('a known lamp shows its state and level, and takes commands', () => {
  const v = view(lamp(1, 6))
  assert.deepEqual(v.shown, { kind: 'state' })
  assert.equal(v.level, 200)
  assert.equal(v.commandable, true)
})

test('an off lamp is off at level 0', () => {
  const v = view(lamp(1, 6, {}, { power: 'off', level: 0 }))
  assert.deepEqual(v.shown, { kind: 'state' })
  assert.equal(v.level, 0)
})

test('a stale lamp reads not known, never off and never its last level, and takes no command', () => {
  const v = view(lamp(1, 6, { source: 'stale' }, { power: 'on', level: 180 }))
  assert.deepEqual(v.shown, { kind: 'unknown', why: 'node 1 not heard' })
  assert.equal(v.level, null)
  assert.equal(v.age, null)
  assert.equal(v.commandable, false)
})

test('a lamp of a node silent in the status is not known even when the cache still calls it cached', () => {
  const v = view(lamp(1, 6, {}, { power: 'off', level: 0 }), true)
  assert.deepEqual(v.shown, { kind: 'unknown', why: 'node 1 silent' })
  assert.equal(v.level, null)
  assert.equal(v.commandable, false)
})

test('a lamp never observed reads not known, keeps no level, and can still be commanded', () => {
  const v = view(lamp(1, 6, { observation_age_ms: null }, { power: 'unknown', level: null }))
  assert.deepEqual(v.shown, { kind: 'unknown', why: 'not observed since its node started' })
  assert.equal(v.level, null)
  assert.equal(v.commandable, true)
})

test('a lamp on with its level not read has no level to draw', () => {
  const v = view(lamp(1, 6, {}, { power: 'on', level: null }))
  assert.deepEqual(v.shown, { kind: 'state' })
  assert.equal(v.level, null)
})

test('an unbound lamp says so and takes no command, on this node as on another', () => {
  for (const node of [ME, 1]) {
    const v = view(lamp(node, 6, { bound: false }))
    assert.deepEqual(v.shown, { kind: 'unbound', why: `not bound on node ${node}` })
    assert.equal(v.commandable, false)
  }
})

test('the standby commands nothing', () => {
  assert.equal(view(lamp(1, 6), false, true).commandable, false)
})

test("another node's lamp shows its observation's age counting on; this node's shows none", () => {
  const l = lamp(1, 6, { observation_age_ms: 2000 })
  assert.equal(lampView(l, { me: ME, readOnly: false, silent: false, readAt: READ_AT, now: READ_AT + 10_000 }).age, '12 s ago')
  assert.equal(view(lamp(ME, 6)).age, null)
})

test('a node read is grouped with its counts and when its set came', () => {
  const g = lampGroup(1, read(1, [lamp(1, 0), lamp(1, 5, {}, { power: 'unknown', level: null })]), ctx())
  assert.equal(g.head, 'Node 1 · dali-1')
  assert.equal(g.note, '2 lamps · 1 lit · 1 not known · updated 3 s ago')
  assert.equal(g.stale, false)
})

test("a silent node's lamps are grouped as last heard, state not known", () => {
  const g = lampGroup(2, read(2, [lamp(2, 16), lamp(2, 17)], 'stale'), ctx({ status: status([[2, false]]) }))
  assert.equal(g.note, 'silent 4 min ago · 2 lamps, state not known')
  assert.equal(g.stale, true)
  assert.ok(g.rows.every((r) => r.view.shown.kind === 'unknown' && r.view.level === null && !r.view.commandable))
})

test('a node not read is named, not drawn empty; a node with no lamps in the cache says nothing was announced', () => {
  assert.equal(lampGroup(4, { kind: 'failed', at: READ_AT }, ctx()).note, LAMPS_NOT_READ)
  assert.equal(lampGroup(3, { kind: 'absent', at: READ_AT }, ctx()).note, NO_LAMP_ANNOUNCED)
  assert.equal(lampGroup(3, LAMPS_PENDING, ctx()).note, 'reading…')
})

test('the nodes listed are this one, the status nodes and the summary nodes, in order', () => {
  assert.deepEqual(lampNodes(2, status([[0, true], [5, false]]), [summaryRow(3)]), [0, 2, 3, 5])
})

const groups = () => [
  lampGroup(ME, read(ME, [lamp(ME, 6, { name: 'Hall' }), lamp(ME, 60, { name: 'Desk' })], 'own'), ctx()),
  lampGroup(1, read(1, [lamp(1, 6, { name: 'Storage' })]), ctx()),
  lampGroup(4, { kind: 'failed', at: READ_AT }, ctx()),
]

test('the search takes whole address tokens: VL6 is lamp 6, never lamp 60, and N1 is node 1', () => {
  const vl6 = filterLampGroups(groups(), 'VL6')
  assert.deepEqual(vl6.flatMap((g) => g.rows.map((r) => r.address)), ['N0·VL6', 'N1·VL6'])
  const n1 = filterLampGroups(groups(), 'N1')
  assert.deepEqual(n1.flatMap((g) => g.rows.map((r) => r.address)), ['N1·VL6'])
  const both = filterLampGroups(groups(), 'n1·vl6')
  assert.deepEqual(both.flatMap((g) => g.rows.map((r) => r.address)), ['N1·VL6'])
})

test('the search matches names on every node and keeps a node not read named', () => {
  const found = filterLampGroups(groups(), 'desk')
  assert.deepEqual(found.map((g) => g.node), [ME, 4])
  assert.deepEqual(found[0].rows.map((r) => r.address), ['N0·VL60'])
  const none = filterLampGroups(groups(), 'VL61')
  assert.deepEqual(none.map((g) => g.node), [4])
  assert.equal(lampTotals(none), '0 lamps on 0 nodes')
})

test('a ClusterLamps frame moves only the nodes whose sets, source or count changed, never for age alone', () => {
  const before = [summaryRow(0, { source: 'own', state_set: null, info_set: null }), summaryRow(1), summaryRow(2)]
  const after = [
    summaryRow(0, { source: 'own', state_set: null, info_set: null, age_ms: null }),
    summaryRow(1, { age_ms: 9000 }),
    summaryRow(2, { state_set: 5 }),
    summaryRow(3),
  ]
  assert.deepEqual(movedLampNodes(before, after), [2, 3])
  assert.deepEqual(movedLampNodes(after, [...after.slice(0, 3), summaryRow(3, { source: 'stale' })]), [3])
})

test('a node gone from the summary is moved too, so its old lamps are read again and not kept as known', () => {
  assert.deepEqual(movedLampNodes([summaryRow(1), summaryRow(2)], [summaryRow(2)]), [1])
  assert.deepEqual(movedLampNodes(null, [summaryRow(1), summaryRow(2)]), [1, 2])
})

test('a stale set of a node still heard says not heard, never silent', () => {
  const g = lampGroup(1, read(1, [lamp(1, 0, { source: 'stale' })], 'stale'), ctx())
  assert.equal(g.note, 'not heard · last set 3 s ago · 1 lamp, state not known')
  assert.deepEqual(g.rows[0].view.shown, { kind: 'unknown', why: 'node 1 not heard' })
  assert.equal(g.rows[0].view.commandable, false)
  assert.equal(skipWhy(g.rows[0]), "node 1 is not heard, its lamps' state is not known")
})

test('a silent node is skipped in the words of the card', () => {
  const g = lampGroup(2, read(2, [lamp(2, 16)], 'stale'), ctx({ status: status([[2, false]]) }))
  assert.equal(skipWhy(g.rows[0]), "node 2 is silent, its lamps' state is not known")
})

test('a lamp whose device does not answer is not counted lit and has no level to draw', () => {
  const absent = lamp(1, 0, {}, { power: 'on', level: 204, error: { code: 'device_absent' } })
  const g = lampGroup(1, read(1, [absent, lamp(1, 1)]), ctx())
  assert.equal(g.note, '2 lamps · 1 lit · updated 3 s ago')
  assert.equal(g.rows[0].view.level, null)
})

const failing = (status: number, code: string, message: string) => () =>
  Promise.reject(Object.assign(new Error(message), { status, code }))

test('a command to this node answers done, to another node only sent', async () => {
  const send = () => Promise.resolve({})
  assert.deepEqual(await sendLamp(send, ME, { node: ME, adapter: 0, lamp: 6 }, { power: 'on' }), { kind: 'done' })
  assert.deepEqual(await sendLamp(send, ME, { node: 1, adapter: 0, lamp: 6 }, { power: 'on' }), { kind: 'sent' })
})

test('a refused lamp command is said in words, with the settings link for the mode causes', async () => {
  const at = { node: 1, adapter: 0, lamp: 6 }
  const stale = await sendLamp(failing(409, 'conflict', 'cluster_lamp_stale'), ME, at, { power: 'on' })
  assert.deepEqual(stale, {
    kind: 'refused',
    text: "The lamp's state is not known: its node has not been heard lately, so nothing was sent.",
    settings: false,
    gone: false,
  })
  const unbound = await sendLamp(failing(409, 'conflict', 'cluster_lamp_unbound'), ME, at, { power: 'on' })
  assert.equal(unbound.kind === 'refused' && unbound.text, 'The lamp is not bound to a device on its node; bind it on that node first.')
  const off = await sendLamp(failing(409, 'conflict', 'cluster_off'), ME, at, { power: 'on' })
  assert.equal(off.kind === 'refused' && off.settings, true)
  const colour = await sendLamp(failing(422, 'unsupported_capability', 'cct'), ME, at, { color_mode: 'cct', color_temperature_kelvin: 3000 })
  assert.equal(colour.kind === 'refused' && colour.text, 'The lamp cannot take that colour: its capabilities do not have it.')
  const gone = await sendLamp(failing(404, 'not_found', 'not_found'), ME, at, { power: 'on' })
  assert.deepEqual(gone.kind === 'refused' && [gone.text, gone.gone], ['Its node no longer shows this lamp; the list reads again.', true])
  const standby = await sendLamp(failing(409, 'controller_standby', 'standby'), ME, at, { power: 'on' })
  assert.equal(standby.kind === 'refused' && standby.text, 'This board is the standby: switch lamps on the active board.')
})

test('a superseded slider step is ignored, not shown as a refusal', () => {
  assert.deepEqual(refusedOutcome({ status: 409, code: 'superseded', message: 'superseded' }), { kind: 'ignored' })
})

test('a level of 0 is Off', () => {
  assert.deepEqual(levelTarget(0), { power: 'off' })
  assert.deepEqual(levelTarget(120), { power: 'on', level: 120 })
})

const SENT_AT = 100_000
const sentOn = (body: TargetStateRequest) => ({ at: SENT_AT, node: 1, body })

test('a command whose lamp has not followed after a few seconds reads no change seen', () => {
  const l = lamp(1, 6, { observation_age_ms: 30_000 }, { power: 'off', level: 0 })
  const sent = sentOn({ power: 'on' })
  assert.equal(followOf(sent, l, SENT_AT + 1000, SENT_AT + 1000), 'waiting')
  assert.equal(followOf(sent, l, SENT_AT + 1000, SENT_AT + NO_CHANGE_MS + 500), 'waiting')
  assert.equal(followOf(sent, l, SENT_AT + NO_CHANGE_MS + 250, SENT_AT + NO_CHANGE_MS + 500), 'no_change')
  assert.equal(noChangeText(1), 'Sent · no change seen on node 1 yet.')
})

test('the no-change note does not read the node pulse: only a cluster lamp is sent a command', () => {
  const pulsing = (accepts_lamps: boolean | null): ClusterStatus => {
    const heard = status([[1, true]])
    return { ...heard, nodes: heard.nodes.map((n) => ({ ...n, accepts_lamps })) }
  }
  const shared = lamp(1, 6)
  assert.equal(view(shared).commandable, true)
  for (const accepts of [true, false, null]) {
    const g = lampGroup(1, read(1, [shared]), ctx({ status: pulsing(accepts) }))
    assert.equal(g.rows[0].view.commandable, true, `pulse ${accepts}`)
  }
  assert.equal(noChangeText(1), 'Sent · no change seen on node 1 yet.')
})

test('a lamp of another node that is not a cluster lamp is read-only and keeps Use in a rule', () => {
  const v = view(lamp(1, 6, { shared: false }))
  assert.deepEqual([v.control, v.commandable, v.ruleButton, v.shown.kind], ['not_shared', false, true, 'state'])
  const row = lampGroup(1, read(1, [lamp(1, 6, { shared: false })]), ctx()).rows[0]
  assert.equal(skipWhy(row), 'the lamp is not a cluster lamp of node 1')
})

test('a cluster lamp of another node and every lamp of this node keep their controls', () => {
  const shared = view(lamp(1, 6, { shared: true }))
  assert.deepEqual([shared.control, shared.commandable, shared.ruleButton], ['controls', true, true])
  const own = view(lamp(ME, 2, { shared: false }))
  assert.deepEqual([own.control, own.commandable, own.ruleButton], ['controls', true, true])
})

test('an unbound lamp says so before whether it is shared, and has no rule button', () => {
  const v = view(lamp(1, 6, { shared: false, bound: false }))
  assert.deepEqual([v.control, v.commandable, v.ruleButton], ['unbound', false, false])
})

test('the read-only row points to the Virtual lamps screen of the lamp node, when its address is heard', () => {
  assert.equal(openNodeText(1), 'Open node 1')
  assert.equal(nodeLampsHref(status([[1, true]]), 1), 'http://10.0.0.1/#/lamps')
  assert.equal(nodeLampsHref(status([[1, true]]), 2), null)
  assert.equal(nodeLampsHref(null, 1), null)
})

test('a command or a batch naming a lamp that is not shared is refused in words', () => {
  const out = refusedOutcome({ status: 409, code: 'conflict', message: 'lamp_not_shared' })
  assert.deepEqual(out, {
    kind: 'refused',
    text: "The lamp is not a cluster lamp of its node, so nothing was sent; it is made one on that node's Virtual lamps screen.",
    settings: false,
    gone: false,
  })
  const batch = refusalOf(409, 'conflict', 'lamp_not_shared', 'records')
  assert.equal(batch.text, out.kind === 'refused' ? out.text : '')
})

test('a lamp that reached the target, or was observed after the command, has followed', () => {
  const lit = lamp(1, 6, { observation_age_ms: 30_000 }, { power: 'on', level: 120 })
  assert.equal(followOf(sentOn({ power: 'on', level: 120 }), lit, SENT_AT + 500, SENT_AT + 9000), 'followed')
  assert.equal(followOf(sentOn({ power: 'on' }), lit, SENT_AT + 500, SENT_AT + 9000), 'followed')
  const clamped = lamp(1, 6, { observation_age_ms: 200 }, { power: 'on', level: 85 })
  assert.equal(followOf(sentOn({ power: 'on', level: 20 }), clamped, SENT_AT + 1000, SENT_AT + 9000), 'followed')
  const before = lamp(1, 6, { observation_age_ms: 30_000 }, { power: 'on', level: 85 })
  assert.equal(followOf(sentOn({ power: 'on', level: 20 }), before, SENT_AT + NO_CHANGE_MS + 250, SENT_AT + 9000), 'no_change')
})

test('a read taken before the command proves nothing', () => {
  const lit = lamp(1, 6, { observation_age_ms: 0 }, { power: 'on', level: 120 })
  assert.equal(followOf(sentOn({ power: 'on', level: 120 }), lit, SENT_AT - 10, SENT_AT + 1000), 'waiting')
})

test('a stale lamp never counts as having followed', () => {
  const stale = lamp(1, 6, { source: 'stale', observation_age_ms: 0 }, { power: 'off', level: 0 })
  assert.equal(followOf(sentOn({ power: 'off' }), stale, SENT_AT + NO_CHANGE_MS + 250, SENT_AT + 9000), 'no_change')
})

const pick = (node: number, id: number, commandable = true): Pick => ({
  key: `${node}:0:${id}`,
  address: { node, adapter: 0, lamp: id },
  label: lampAddress(node, 0, id),
  name: `Lamp ${id}`,
  commandable,
  why: "node 2 is silent, its lamps' state is not known",
})

test('the selection sends one request per lamp, one after another, and reports each', async () => {
  const calls: string[] = []
  let open = 0
  const send = async (node: number, id: number) => {
    open += 1
    assert.equal(open, 1)
    calls.push(`${node}:${id}`)
    await Promise.resolve()
    open -= 1
    if (id === 5) throw Object.assign(new Error('cluster_busy'), { status: 409, code: 'conflict' })
    return {}
  }
  const watched: string[] = []
  const out = await runSelection([pick(ME, 2), pick(1, 0), pick(1, 5), pick(2, 16, false)], { power: 'on' }, send, ME, (p) =>
    watched.push(p.key),
  )
  assert.deepEqual(calls, ['0:2', '1:0', '1:5'])
  assert.deepEqual(watched, ['1:0:0'])
  assert.deepEqual(
    out.map((o) => [o.item, o.verdict, o.text]),
    [
      ['N0·VL2 on', 'done', 'switched on'],
      ['N1·VL0 on', 'sent', 'sent to node 1; its row says if the lamp does not follow'],
      ['N1·VL5 on', 'refused', 'Too many commands are waiting to go out; try again in a moment.'],
      ['N2·VL16 on', 'skipped', "not sent: node 2 is silent, its lamps' state is not known"],
    ],
  )
})

const record = (number: number, lit: number): ClusterRecordItem => ({
  number,
  home_node: 0,
  birth_mark: { generation: 1, nonce: 1 },
  name: `CH${number}`,
  revision: 1,
  source: 'own',
  state: { on: lit > 0, lit, known: 4, members: 4, parts_unknown: 0 },
})

const part = (node: number, lit: number): ClusterNodePart => ({
  node,
  adapter: 0,
  group: 3,
  record: { number: 3, birth_mark: { generation: 1, nonce: 1 } },
  send: true,
  accept: true,
  revision: 1,
  taken: false,
  lamps: [],
  source: node === ME ? 'own' : 'cached',
  link: 'live',
  wire_fault: null,
  state: { on: lit > 0, commanded: true, lit, known: 2, members: 2, fresh: true },
})

const world = () => ({
  at: 1000,
  records: { channel: [record(3, 1)], scene: [] },
  own: { channel: [part(ME, 1)], scene: [] },
  all: { channel: [part(ME, 1), part(1, 0), part(2, 0)], scene: [] },
  unread: { channel: [2], scene: [] },
})

test("a frame's moved node replaces only that node's parts and the channel list's state", () => {
  const r = addRefresh(NO_REFRESH, { at: 2000, value: [record(3, 3)] }, { 1: { at: 2000, value: [part(1, 2)] } })
  const merged = withRefresh(world(), r, ME)
  assert.equal(merged.records.channel[0].state?.lit, 3)
  assert.deepEqual(merged.all.channel.map((p) => [p.node, p.state?.lit]), [[0, 1], [1, 2], [2, 0]])
  assert.deepEqual(merged.own.channel.map((p) => p.node), [ME])
  assert.deepEqual(merged.unread.channel, [2])
  const read2 = withRefresh(world(), addRefresh(r, null, { 2: { at: 2000, value: [part(2, 1)] } }), ME)
  assert.deepEqual(read2.unread.channel, [])
})

test('an answer older than what is shown never overwrites it', () => {
  const newer = addRefresh(NO_REFRESH, { at: 3000, value: [record(3, 3)] }, { 1: { at: 3000, value: [part(1, 2)] } })
  const late = addRefresh(newer, { at: 2000, value: [record(3, 0)] }, { 1: { at: 2000, value: [part(1, 0)] } })
  const merged = withRefresh(world(), late, ME)
  assert.equal(merged.records.channel[0].state?.lit, 3)
  assert.equal(merged.all.channel.find((p) => p.node === 1)?.state?.lit, 2)
  const olderThanWorld = addRefresh(NO_REFRESH, { at: 500, value: [record(3, 0)] }, {})
  const w = world()
  assert.equal(withRefresh(w, olderThanWorld, ME), w)
})
