import type {
  ClusterBlockState,
  ClusterIgnored,
  ClusterInfo,
  ClusterNode,
  ClusterOwn,
  ClusterSettings,
  ClusterStatus,
} from '../api/types.js'
import { fieldsOnScreen, unsavedLineOf, withFieldEdit } from './field-edits.js'

export const CLUSTER_NODE_COUNT = 8
export const MAX_CLUSTER_NAME_BYTES = 64
export const PORT_MIN = 1
export const PORT_MAX = 65535

export type ClusterField = Exclude<keyof ClusterSettings, 'read_only' | 'block'>

export type Tone = 'plain' | 'ok' | 'warn' | 'err'

const FIELD_LABELS: [ClusterField, string][] = [
  ['enabled', 'Enabled'],
  ['cluster_name', 'Cluster name'],
  ['node_number', 'Node number'],
  ['port', 'Port'],
  ['forward_operator', 'Forward operator'],
  ['forward_home_assistant', 'Forward Home Assistant'],
  ['forward_hcl', 'Forward HCL'],
  ['forward_rules', 'Forward rules'],
  ['forward_foreign_master', 'Forward foreign master'],
  ['send_all_lamps', 'Send “all lamps”'],
  ['accept_all_lamps', 'Accept “all lamps”'],
  ['share_input_events', 'Share input events'],
  ['wire_same_as', 'DALI bus'],
  ['wire_protection', 'Loop protection'],
]

export function unsavedLine(patch: Partial<ClusterSettings>): string {
  return unsavedLineOf(FIELD_LABELS, patch)
}

export type RefusalField = ClusterField | 'record_name' | 'record_number' | 'part'

export type RefusalScope = 'settings' | 'records' | 'commands' | 'lamps'

export interface Refusal {
  field: RefusalField | null
  text: string
}

const CONFLICTS: Record<string, Refusal> = {
  cluster_name_required: {
    field: 'cluster_name',
    text: 'A cluster needs a name before it can be turned on.',
  },
  wire_names_this_node: {
    field: 'wire_same_as',
    text: 'This node cannot name its own bus: keep “own bus” or choose another node.',
  },
  wire_protection_required: {
    field: 'wire_protection',
    text: 'Loop protection stays on while the foreign master is forwarded and the bus is shared.',
  },
  cluster_node_number_pinned: {
    field: 'node_number',
    text: 'The node number is fixed while this node is the home of channels or scenes.',
  },
  cluster_node_redundant: {
    field: 'node_number',
    text: 'Turn redundancy off on this board first: a board of a pair gives up its records when it takes another number.',
  },
  cluster_number_of_another_node: {
    field: 'record_number',
    text: 'That number is in the block of another node: create it on that node.',
  },
  cluster_number_taken: { field: 'record_number', text: 'That number is taken.' },
  cluster_block_full: { field: 'record_number', text: 'All 16 numbers of this node’s block are taken.' },
  cluster_nonce_taken: {
    field: 'record_number',
    text: 'The new record’s random mark met a live one twice; create it again.',
  },
  cluster_stale_revision: {
    field: 'record_name',
    text: 'Renamed elsewhere since this page read it; the current name is shown.',
  },
  cluster_record_not_live: {
    field: 'part',
    text: 'The record was deleted or created again since this page read it; nothing was linked.',
  },
  cluster_channel_is_a_switch: {
    field: 'part',
    text: 'This channel is a switch without lamps: no group or lamp can be linked to it.',
  },
  cluster_part_taken: {
    field: 'part',
    text: 'The group or scene is the part of another record; nothing was moved.',
  },
  cluster_record_linked: {
    field: 'part',
    text: 'The record already has a part of this node on this adapter; the row reads again.',
  },
  cluster_off: { field: null, text: 'The cluster is off. Turn it on in Cluster settings.' },
  cluster_no_address: { field: null, text: 'This node has no network address yet, so nothing can be sent.' },
  cluster_not_running: {
    field: null,
    text: 'This node does not hold its number yet — its port is not bound, or it is still listening or waiting.',
  },
  cluster_busy: { field: null, text: 'Too many commands are waiting to go out; try again in a moment.' },
  cluster_lamp_stale: {
    field: null,
    text: "The lamp's state is not known: its node has not been heard lately, so nothing was sent.",
  },
  cluster_lamp_unbound: {
    field: null,
    text: 'The lamp is not bound to a device on its node; bind it on that node first.',
  },
  lamp_not_shared: {
    field: null,
    text: "The lamp is not a cluster lamp of its node, so nothing was sent; it is made one on that node's Virtual lamps screen.",
  },
  cluster_block_unsettled: {
    field: null,
    text: 'This node is still listening to its neighbours after its start; creating, renaming and deleting wait until that round ends.',
  },
  cluster_group_linked: {
    field: 'part',
    text: 'The group is in a cluster channel as it is: the controller does not change the lamps of a linked group.',
  },
  cluster_part_composed: { field: 'part', text: 'The group is taken for another channel; nothing was moved.' },
  cluster_part_empty: { field: 'part', text: 'A new part needs at least one lamp: add lamps, or choose a group.' },
  cluster_group_edits_pending: {
    field: 'part',
    text: 'The node has unapplied changes on its Groups screen. Apply or discard them there first.',
  },
  cluster_lamps_in_progress: {
    field: 'part',
    text: 'A batch of lamps is already being written on the node; try again when it ends.',
  },
  group_apply_in_progress: {
    field: 'part',
    text: 'The node is applying its Groups screen; try again when that ends.',
  },
  cluster_node_silent: { field: null, text: 'The node is silent, so nothing was sent. Its part stays as it was.' },
  cluster_relay_pending: {
    field: null,
    text: 'Another change to this target is still on its way to the node; it is followed first. Apply again when it ends.',
  },
  cluster_node_contested: {
    field: null,
    text: "Another board holds this node's number as well; nothing of this node's block can be created, renamed or deleted until one of them gives the number up.",
  },
}

const STANDBY: Record<RefusalScope, string> = {
  settings: 'This board is the standby: change the settings on the active board.',
  records: 'This board is the standby: edit channels and scenes on the active board.',
  commands: 'This board is the standby: switch channels and recall scenes on the active board.',
  lamps: 'This board is the standby: switch lamps on the active board.',
}

const OUT_OF_RANGE: Record<RefusalScope, string> = {
  settings: 'A value is out of range: node 0–7, port 1–65535, name up to 64 bytes.',
  records: 'A value is out of range: number 0–127, name up to 64 bytes.',
  commands: 'A value is out of range: level 0–254.',
  lamps: 'A value is out of range: level 0–254, colour within its range.',
}

const BY_CODE: Record<string, Refusal> = {
  superseded: { field: null, text: 'Replaced by a later command to the same target.' },
  execution_failed: { field: null, text: 'The frame did not leave this node: the network send failed.' },
  unsupported_capability: { field: null, text: 'The lamp cannot take that colour: its capabilities do not have it.' },
  cluster_relay_busy: { field: null, text: 'Too many changes are on their way to other nodes; try again in a moment.' },
  payload_too_large: { field: null, text: 'The request is too large for the node to take.' },
}

export const LAMPS_FAILURES: Record<string, string> = {
  cluster_no_free_group: 'No free DALI group on the node: every group is used on its bus.',
  cluster_group_unknown: 'Whether a free group is empty could not be told on the bus; nothing was taken. Try again.',
  cluster_lamps_uncommitted: 'The node did not confirm saving the lamps; nothing was written on the gear, and the next read shows whether it saved them.',
  cluster_lamps_no_matrix: 'The node has no group table to write the lamps into.',
}

export function lampsFailureText(message: string | undefined): string {
  if (!message) return 'The lamps were not written.'
  if (message in LAMPS_FAILURES) return LAMPS_FAILURES[message]
  if (message in CONFLICTS) return CONFLICTS[message].text
  return `The lamps were not written: ${message}`
}

const UNREACHABLE: Record<string, string> = {
  no_socket: 'no connection was free on this node',
  connect_failed: 'the connection failed',
  bad_url: 'its address is not usable',
  cluster_node_silent: 'it is silent',
  cluster_no_address: 'this node has no network address',
  controller_passive: 'this board is passive',
}

export function unreachableText(node: number, cause: string | undefined): string {
  const why = cause && cause in UNREACHABLE ? UNREACHABLE[cause] : cause ?? 'no connection'
  return `Not sent: node ${node} could not be reached (${why}).`
}

export function unknownText(node: number): string {
  return `Sent, no answer yet — node ${node}'s next announcement decides.`
}

export function notAppliedText(node: number): string {
  return `Not applied: node ${node}'s announcement after the request does not show it.`
}

const RULE_CAUSES: Record<string, string> = {
  condition_unevaluable: 'A condition could not be evaluated.',
  effect_budget: 'The rule reached its limit of effects for one firing.',
  chain_depth_exceeded: 'Rules triggered each other too deep; the chain was stopped.',
  controller_passive: 'This board is passive: its rules command nothing.',
  cluster_off: 'The cluster is off: turn it on in Cluster settings.',
  cluster_no_address: 'This node has no network address yet: nothing went to the cluster.',
  cluster_not_running: 'This node does not hold its cluster number yet: nothing went to the cluster.',
  cluster_busy: 'Too many cluster commands were waiting to go out: one was dropped.',
  cluster_command_unsupported: 'The cluster cannot carry that command.',
  cluster_target_unknown: 'The cluster does not know that target: no such channel, scene, lamp or input.',
  cluster_state_unknown: 'The state the rule reads is not known in the cluster.',
  lamp_not_shared: 'The lamp is not a cluster lamp of its node: other nodes do not command it.',
  cluster_node_silent: 'A node of the cluster is silent: its lamps were not commanded.',
  cluster_send_failed: 'The cluster frame did not leave this node: the network send failed.',
}

export function ruleCauseText(cause: string): string {
  return RULE_CAUSES[cause] ?? cause
}

const GONE = 'No node knows this record any more; the list reads again.'
const LAMP_GONE = 'Its node no longer shows this lamp; the list reads again.'

export function refusalOf(
  status: number | undefined,
  code: string,
  message: string,
  scope: RefusalScope = 'settings',
): Refusal {
  if (status === 409 && code === 'conflict' && message in CONFLICTS) return CONFLICTS[message]
  if (code === 'controller_standby') return { field: null, text: STANDBY[scope] }
  if (status === 422 && code === 'invalid_value') return { field: null, text: OUT_OF_RANGE[scope] }
  if (code in BY_CODE) return BY_CODE[code]
  if (status === 404 && code === 'not_found' && scope !== 'settings') return { field: null, text: scope === 'lamps' ? LAMP_GONE : GONE }
  const detail = message && message !== code ? ` — ${message}` : ''
  const head = status === undefined ? code : `${status} ${code}`
  return { field: null, text: `Refused: ${head}${detail}` }
}

export function forgetRefusal(node: number, status: number | undefined, message: string): string {
  if (status === 409 && message === 'node_heard') {
    return `Node ${node} is heard again; only a silent node can be forgotten.`
  }
  return `Node ${node} was not forgotten${message ? ` — ${message}` : ''}.`
}

export function forgetLabel(armed: boolean): string {
  return armed ? 'Sure?' : 'Forget'
}

export function forgettable(node: ClusterNode, readOnly: boolean): boolean {
  return !node.heard && !readOnly
}

export function utf8Bytes(text: string): number {
  return new TextEncoder().encode(text).length
}

export function clipName(raw: string): string {
  const points = Array.from(raw.trim())
  while (utf8Bytes(points.join('')) > MAX_CLUSTER_NAME_BYTES) points.pop()
  return points.join('')
}

export function parsePort(raw: string): number | null {
  const text = raw.trim()
  if (!/^\d+$/.test(text)) return null
  const port = Number(text)
  return port >= PORT_MIN && port <= PORT_MAX ? port : null
}

export function pinReason(info: ClusterInfo | null, board: ClusterOwn | undefined): string | null {
  const own = info?.nodes.find((row) => row.source === 'own')
  if (!own || own.channels + own.scenes === 0 || leavesSplitPair(board)) return null
  const parts = [plural(own.channels, 'channel'), plural(own.scenes, 'scene')].filter(Boolean)
  return `Fixed while this node is the home of ${parts.join(' and ')}. Both boards of a pair share it.`
}

function plural(count: number, noun: string): string {
  if (count === 0) return ''
  return `${count} ${noun}${count === 1 ? '' : 's'}`
}

export interface Option {
  value: number | null
  label: string
}

function holderOf(status: ClusterStatus | null, node: number): string | null {
  return status?.nodes.find((row) => row.node === node)?.board ?? null
}

export function nodeNumberOptions(status: ClusterStatus | null, own: number): Option[] {
  return Array.from({ length: CLUSTER_NODE_COUNT }, (_, node) => {
    const holder = node === own ? null : holderOf(status, node)
    return { value: node, label: holder ? `${node} · held by ${holder}` : String(node) }
  })
}

export function wireOptions(status: ClusterStatus | null, own: number, current: number | null): Option[] {
  const options: Option[] = [{ value: null, label: 'Own bus' }]
  for (let node = 0; node < CLUSTER_NODE_COUNT; node++) {
    if (node === own && current !== own) continue
    const holder = holderOf(status, node)
    const suffix = node === own ? ' (this node)' : holder ? ` · ${holder}` : ''
    options.push({ value: node, label: `Same bus as node ${node}${suffix}` })
  }
  return options
}

const SECOND = 1000
const MINUTE = 60 * SECOND
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
const LONGEST_AGE_MS = 2 ** 30

export function ageText(ms: number): string {
  if (ms >= LONGEST_AGE_MS) return 'over 12 days ago'
  if (ms < MINUTE) return `${Math.floor(ms / SECOND)} s ago`
  if (ms < HOUR) return `${Math.floor(ms / MINUTE)} min ago`
  if (ms < DAY) return `${Math.floor(ms / HOUR)} h ago`
  return `${Math.floor(ms / DAY)} d ago`
}

export interface Verdict {
  tone: Tone
  text: string
}

export function heardVerdict(node: ClusterNode, sinceReadMs: number): Verdict {
  if (node.heard) return { tone: 'ok', text: ageText(node.age_ms) }
  return { tone: 'warn', text: ageText(node.age_ms + Math.max(0, sinceReadMs)) }
}

export function pollIsCurrent(framesBeforePoll: number, framesNow: number): boolean {
  return framesBeforePoll === framesNow
}

export function nodeSummary(node: ClusterNode, own: ClusterOwn): Verdict[] {
  const out: Verdict[] = []
  if (node.split) out.push({ tone: 'err', text: 'pair split' })
  if (node.wire === node.node) out.push({ tone: 'plain', text: 'own bus' })
  else if (node.wire === own.wire) out.push({ tone: 'plain', text: 'same bus as this node' })
  else out.push({ tone: 'plain', text: `same bus as node ${node.wire}` })
  if (!node.wire_protection) out.push({ tone: 'warn', text: 'loop protection off' })
  if (node.sequence_gaps > 0) {
    out.push({ tone: 'plain', text: `${node.sequence_gaps} frame${node.sequence_gaps === 1 ? '' : 's'} missed` })
  }
  return out
}

export function showsHomeAssistant(node: ClusterNode): boolean {
  return node.home_assistant_face === true
}

export function nodeHref(node: ClusterNode): string {
  return `http://${node.address}/`
}

export interface Reason {
  text: string
  name: string | null
}

export function ignoredReason(row: ClusterIgnored, status: ClusterStatus): Reason {
  switch (row.reason) {
    case 'other_cluster':
      return { text: 'Another cluster name: ', name: row.cluster_name ?? '' }
    case 'waiting':
      return { text: `Waits for node ${row.node}, which another board holds.`, name: null }
    case 'number_held': {
      const holder = row.node === status.own.node_number ? status.own.board : holderOf(status, row.node)
      const by = holder ? `, which ${holder} holds` : ', which another board holds'
      return { text: `Says it is node ${row.node}${by}. Give it a free number.`, name: null }
    }
  }
}

const OWN_STATE: Record<ClusterOwn['state'], (own: ClusterOwn, port: number) => Verdict> = {
  off: () => ({ tone: 'plain', text: 'off' }),
  no_address: () => ({ tone: 'warn', text: 'no network address yet' }),
  bind_failed: (_, port) => ({ tone: 'err', text: `port ${port} not bound — retrying` }),
  standby: () => ({ tone: 'plain', text: 'listening — standby' }),
  listening: () => ({ tone: 'plain', text: 'listening' }),
  waiting: (own) => ({
    tone: 'err',
    text: `waiting — node ${own.node_number} is held by ${own.number_held_by ?? 'another board'}`,
  }),
  running: () => ({ tone: 'ok', text: 'running' }),
}

export function ownVerdict(own: ClusterOwn, port: number): Verdict {
  return OWN_STATE[own.state](own, port)
}

export function executorVerdict(own: ClusterOwn): Verdict {
  if (own.state === 'off') return { tone: 'plain', text: 'cluster off' }
  if (own.wire_chain) return { tone: 'warn', text: 'this node names a bus that names another' }
  const owner = own.wire_owner
  if (!owner) return { tone: 'plain', text: 'nobody yet' }
  if (owner.this_node) return { tone: 'ok', text: 'this node executes' }
  return { tone: 'plain', text: `node ${owner.node} executes · ${owner.board}` }
}

export interface NodeLine {
  board: string | null
  text: string
  tone: Tone
  href: string
}

const CLUSTER_HREF = '#/settings/cluster'

export function nodeLine(status: ClusterStatus | null): NodeLine | null {
  if (!status) return null
  const own = status.own
  const board = own.board
  const n = own.node_number
  const line = (text: string, tone: Tone, href = CLUSTER_HREF): NodeLine => ({ board, text, tone, href })
  if (own.state === 'off') return null
  if (own.split_pair) return line(own.yields_number ? 'Pair split · take another number' : 'Pair split · the other board moves', 'err')
  if (own.state !== 'waiting' && own.block === 'contested') return line(`Node ${n} · another board holds it too`, 'err')
  switch (own.state) {
    case 'waiting':
      return line(`Node ${n} is taken by ${own.number_held_by ?? 'another board'}`, 'err')
    case 'bind_failed':
      return line(`Node ${n} · port not bound`, 'err')
    case 'no_address':
      return line(`Node ${n} · no network address`, 'warn')
    case 'standby':
    case 'listening':
      return line(`Node ${n} · listening`, 'plain')
    case 'running':
      return runningLine(status, line)
  }
}

function runningLine(status: ClusterStatus, line: (text: string, tone: Tone) => NodeLine): NodeLine {
  const n = status.own.node_number
  const others = status.nodes.filter((row) => row.node !== n)
  if (others.length === 0) return line(`Node ${n} · no other node heard`, 'plain')
  const heard = others.filter((row) => row.heard).length
  return line(`Node ${n} · ${heard} of ${others.length} heard`, heard < others.length ? 'warn' : 'plain')
}

export function toneClass(base: string, tone: Tone): string {
  return tone === 'plain' ? base : `${base} ${tone}`
}

export interface Draft {
  edits: Partial<ClusterSettings> | null
  refusal: Refusal | null
}

export const NO_DRAFT: Draft = { edits: null, refusal: null }

export function editDraft(draft: Draft, change: Partial<ClusterSettings>, data: ClusterSettings, busy: boolean): Draft {
  if (busy || data.read_only) return draft
  return { edits: withFieldEdit(draft.edits ?? {}, change, data), refusal: null }
}

export function draftOnRead(draft: Draft, data: ClusterSettings): Draft {
  if (data.read_only) return draft.edits || draft.refusal ? NO_DRAFT : draft
  if (!draft.edits) return draft
  const kept = withFieldEdit(draft.edits, {}, data)
  return Object.keys(kept ?? {}).length < Object.keys(draft.edits).length ? { ...draft, edits: kept } : draft
}

export function settingsShown(draft: Draft, data: ClusterSettings): ClusterSettings {
  return data.read_only ? data : fieldsOnScreen(draft.edits ?? {}, data)
}

export function nodesEmptyText(status: ClusterStatus | null): string {
  if (!status) return 'Reading the cluster status…'
  return status.own.state === 'off' ? 'Nothing is heard while the cluster is off.' : 'No other node heard yet.'
}

const BLOCK_VERDICT: Record<ClusterBlockState, Verdict | null> = {
  settled: null,
  listening: { tone: 'plain', text: 'listening to the neighbours' },
  contested: { tone: 'err', text: 'another board holds this number' },
  passive: { tone: 'plain', text: 'standby · edited on the active board' },
  off: { tone: 'plain', text: 'cluster off · edited as stored' },
}

export const BLOCK_HINT =
  'For a moment after it starts, the node listens to its neighbours and takes back any record of its block they keep a copy of. Until then channels and scenes of this node cannot be created, renamed or deleted.'

export function inListeningRound(own: Pick<ClusterOwn, 'state'>): boolean {
  return own.state === 'running' || own.state === 'listening'
}

export function blockVerdict(own: Pick<ClusterOwn, 'state' | 'block'>): Verdict | null {
  if (own.block === 'listening' && !inListeningRound(own)) return { tone: 'plain', text: 'waiting for this node to run' }
  return BLOCK_VERDICT[own.block]
}

export interface WayOut {
  verdict: Verdict
  text: string
  partner: ClusterNode | null
}

const TAKE_ANOTHER: Verdict = { tone: 'err', text: 'take another number' }

function leavesSplitPair(own: ClusterOwn | undefined): boolean {
  return own?.split_pair === true && own.yields_number
}

export function contestWayOut(status: ClusterStatus | null): WayOut | null {
  const own = status?.own
  if (!status || !own || own.block !== 'contested') return null
  const n = own.node_number
  const partner = status.nodes.find((row) => row.node === n) ?? null
  const other = own.number_held_by ?? partner?.board ?? 'another board'
  if (own.state === 'waiting') {
    const text = `Node ${n} is held by ${other} of another installation, which keeps it. Give one of the two boards another number; a board stays on its number while it is the home of channels or scenes.`
    return { verdict: { tone: 'err', text: 'number taken' }, text, partner: null }
  }
  if (!own.split_pair) return null
  if (own.yields_number) {
    const text = `This board and ${other} both run node ${n} as one pair. Give this board another number: the pair's channels and scenes stay with ${other}. If both boards still share one DALI bus, choose “same bus as node ${n}” in the same change. Then give this board its own installation on Settings › Home Assistant.`
    return { verdict: TAKE_ANOTHER, text, partner: null }
  }
  const text = `This board and ${other} both run node ${n} as one pair. The board with the lower hardware address keeps the number: give ${other} another number on its own page, and the pair's channels and scenes stay here.`
  return { verdict: { tone: 'err', text: 'the other board moves' }, text, partner }
}

export const FOREIGN_HOLD =
  "This node shares its DALI bus. The node that executes on it holds a foreign master's command about 70 ms, and dimming about 220 ms, before forwarding it: a neighbour's own frame for the same lamps cancels it in that time, so the light is not changed twice."

function busNeighbours(own: ClusterOwn, nodes: ClusterNode[]): ClusterNode[] {
  return nodes.filter((n) => n.node !== own.node_number && n.wire === own.wire)
}

export function sharesWire(own: ClusterOwn | undefined, nodes: ClusterNode[], wireSameAs: number | null): boolean {
  if (wireSameAs !== null) return true
  return own !== undefined && busNeighbours(own, nodes).length > 0
}

export const UNPROTECTED_VERDICT: Verdict = { tone: 'err', text: 'not forwarded · bus unprotected' }

export function unprotectedText(own: ClusterOwn, nodes: ClusterNode[], protectedHere: boolean): string | null {
  if (!own.unprotected_wire) return null
  const off = busNeighbours(own, nodes).filter((n) => n.heard && !n.wire_protection)
  const where = [...(protectedHere ? [] : ['here']), ...off.map((n) => `at node ${n.node} (${n.board})`)]
  const at = where.length === 0 ? 'at a node of this bus' : where.join(' and ')
  const there = where.length === 1 && where[0] === 'here' ? 'here' : 'there'
  return `Loop protection is off on this shared bus ${at}. Turn it on ${there}, or stop forwarding the foreign master.`
}
