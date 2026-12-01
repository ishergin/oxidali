import type { ClusterLamp, ClusterNode, ClusterNodePart, ClusterOwn, ClusterRecord, ClusterStatus, RuntimeState } from '../src/api/types.js'
import type { OwnParts, Records } from '../src/screens/cluster-records.js'

export function rec(number: number, over: Partial<ClusterRecord> = {}): ClusterRecord {
  return {
    number,
    home_node: Math.floor(number / 16),
    birth_mark: { generation: 1, nonce: 100 + number },
    name: `Channel ${number}`,
    revision: 1,
    source: Math.floor(number / 16) === 0 ? 'own' : 'cached',
    ...over,
  }
}

export function part(r: ClusterRecord, local: number, over: Partial<ClusterNodePart> = {}): ClusterNodePart {
  return {
    adapter: 0,
    group: local,
    record: { number: r.number, birth_mark: r.birth_mark },
    send: true,
    accept: false,
    revision: 1,
    taken: false,
    lamps: [],
    node: 0,
    source: 'own',
    link: 'live',
    wire_fault: null,
    ...over,
  }
}

export function taken(r: ClusterRecord, local: number, ids: number[], over: Partial<ClusterNodePart> = {}): ClusterNodePart {
  const lamps = ids.map((id) => ({ virtual_lamp_id: id, mark: 'written' as const }))
  return part(r, local, { taken: true, accept: true, lamps, ...over })
}

export function scenePart(r: ClusterRecord, local: number, over: Partial<ClusterNodePart> = {}): ClusterNodePart {
  return { ...part(r, 0, over), group: undefined, scene: local }
}

const runtime: RuntimeState = {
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
}

export function lamp(node: number, id: number, over: Partial<ClusterLamp> = {}): ClusterLamp {
  return {
    adapter_id: 0,
    virtual_lamp_id: id,
    channels: [],
    name: `Lamp ${id}`,
    device_type_effective: 'dt6',
    device_type_source: 'discovered',
    color_mode_effective: 'brightness',
    color_mode_source: 'discovered',
    ha_entity_enabled: true,
    state: runtime,
    capabilities: { brightness: true, cct: false, xy: false, rgb: false, rgbwaf: false, scenes: true, groups: true },
    cluster_address: { node, adapter: 0, lamp: id },
    source: node === 0 ? 'own' : 'cached',
    bound: true,
    observation_age_ms: 2000,
    home_assistant: null,
    shared: true,
    ...over,
  }
}

export const CH2 = rec(2, { name: 'Corridor' })
export const CH5 = rec(5, { name: 'Hall' })
export const CH9 = rec(9, { name: 'Porch' })
export const CH20 = rec(20, { name: 'Office' })
export const CS0 = rec(0, { name: 'Evening' })

export function view(channel: ClusterNodePart[] = [], scene: ClusterNodePart[] = [], unread: number[] = []) {
  const records: Records = { channel: [CH2, CH5, CH9, CH20], scene: [CS0] }
  const all: OwnParts = { channel, scene }
  return { records, all, unread: { channel: unread, scene: unread } }
}

export function own(over: Partial<ClusterOwn> = {}): ClusterOwn {
  return {
    state: 'running',
    node_number: 1,
    wire: 1,
    board: 'dali-9b07e4',
    boot_epoch: 7,
    wire_owner: { node: 1, board: 'dali-9b07e4', this_node: true },
    split_pair: false,
    wire_chain: false,
    unprotected_wire: false,
    number_held_by: null,
    yields_number: false,
    block: 'settled',
    home_assistant_face: { state: 'off', node: null },
    ...over,
  }
}

export function clusterNode(node: number, over: Partial<ClusterNode> = {}): ClusterNode {
  return {
    node,
    board: `dali-${node}`,
    address: `10.0.0.${node}`,
    installation: 'x',
    wire: node,
    wire_protection: true,
    home_assistant_face: null,
    accepts_lamps: null,
    shares_inputs: null,
    heard: true,
    age_ms: 1_000,
    sequence_gaps: 0,
    split: false,
    ...over,
  }
}

export function statusOf(nodes: ClusterNode[]): ClusterStatus {
  return { own: own({ node_number: 0 }), nodes, ignored: [] }
}
