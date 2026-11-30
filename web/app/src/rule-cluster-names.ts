import type {
  ClusterInfoNode,
  ClusterInputDeviceInstances,
  ClusterLamp,
  ClusterLampsNode,
  ClusterRecord,
} from './api/types.js'
import { commentName, type RuleTarget } from './rule-handoff.js'
import { codeOf, lexLine, NEWLINE } from './rule-lexis.js'

export interface ClusterRef {
  row: number
  from: number
  to: number
  target: RuleTarget
  comment: string | null
}

export interface NodeNames<T> {
  kind: 'read' | 'failed'
  items: T[]
}

export interface ClusterNames {
  channels: ClusterRecord[] | null
  scenes: ClusterRecord[] | null
  lamps: Map<number, NodeNames<ClusterLamp>>
  inputs: Map<number, NodeNames<ClusterInputDeviceInstances>>
}

export type NameLookup =
  | { kind: 'named'; name: string }
  | { kind: 'absent'; text: string }
  | { kind: 'unread'; text: string }

export interface AddressHint {
  ref: ClusterRef
  lookup: NameLookup
  stale: boolean
}

const CALL = /\bcluster\s*\.\s*(lamp|channel|scene|input)\s*\(([^()]*)\)/g
const INT = /^\d+$/
const NAMED = /^([a-z_]+)\s*=\s*(\d+)$/
const DEFAULT_ADAPTER = 0
const SLOTS: Record<RuleTarget['kind'], number> = { channel: 1, scene: 1, lamp: 2, input: 3 }
const NAMED_KEYS: Record<RuleTarget['kind'], readonly string[]> = {
  channel: [],
  scene: [],
  lamp: ['adapter'],
  input: ['adapter', 'dev', 'inst'],
}
const INPUT_SLOT_KEYS = ['', 'dev', 'inst']

interface Args {
  numbers: number[]
  named: Map<string, number>
}

function parseArgs(text: string): Args | null {
  const numbers: number[] = []
  const named = new Map<string, number>()
  const parts = text.trim() === '' ? [] : text.split(',').map((p) => p.trim())
  for (const part of parts) {
    const kv = NAMED.exec(part)
    if (kv !== null) {
      if (named.has(kv[1])) return null
      named.set(kv[1], Number(kv[2]))
    } else if (INT.test(part) && named.size === 0) {
      numbers.push(Number(part))
    } else {
      return null
    }
  }
  return { numbers, named }
}

function slotsOf(kind: RuleTarget['kind'], args: Args): number[] | null {
  if ([...args.named.keys()].some((k) => !NAMED_KEYS[kind].includes(k))) return null
  const slots = [...args.numbers]
  if (kind === 'input') {
    for (let i = slots.length; i < SLOTS.input; i += 1) {
      const value = args.named.get(INPUT_SLOT_KEYS[i])
      if (value === undefined) return null
      slots.push(value)
    }
    if (args.numbers.length > 1 && args.named.has('dev')) return null
    if (args.numbers.length > 2 && args.named.has('inst')) return null
  }
  return slots.length === SLOTS[kind] ? slots : null
}

export function targetOf(kind: string, argText: string): RuleTarget | null {
  if (!(kind in SLOTS)) return null
  const k = kind as RuleTarget['kind']
  const args = parseArgs(argText)
  const slots = args === null ? null : slotsOf(k, args)
  if (args === null || slots === null) return null
  const adapter = args.named.get('adapter') ?? DEFAULT_ADAPTER
  switch (k) {
    case 'channel':
      return { kind: 'channel', number: slots[0] }
    case 'scene':
      return { kind: 'scene', number: slots[0] }
    case 'lamp':
      return { kind: 'lamp', node: slots[0], lamp: slots[1], adapter }
    case 'input':
      return { kind: 'input', node: slots[0], device: slots[1], instance: slots[2], adapter }
  }
}

function lineRefs(line: string, row: number): ClusterRef[] {
  const code = codeOf(line)
  const refs: ClusterRef[] = []
  for (const m of code.matchAll(CALL)) {
    const target = targetOf(m[1], m[2])
    if (target !== null) refs.push({ row, from: m.index, to: m.index + m[0].length, target, comment: null })
  }
  const at = lexLine(line).comment
  if (refs.length === 1 && at !== null) {
    const text = commentName(line.slice(at + 1))
    refs[0].comment = text === '' ? null : text
  }
  return refs
}

export function clusterRefs(source: string): ClusterRef[] {
  return source.split(NEWLINE).flatMap((line, row) => lineRefs(line, row))
}

function recordName(list: ClusterRecord[] | null, number: number, what: string): NameLookup {
  if (list === null) return { kind: 'unread', text: `the cluster's ${what}s are not read yet` }
  const rec = list.find((r) => r.number === number)
  return rec ? { kind: 'named', name: rec.name } : { kind: 'absent', text: `no ${what} ${number} in the cluster` }
}

function nodeRead<T>(map: Map<number, NodeNames<T>>, node: number): NodeNames<T> | NameLookup {
  const read = map.get(node)
  if (read === undefined) return { kind: 'unread', text: `node ${node} is not read yet` }
  if (read.kind === 'failed') return { kind: 'unread', text: `node ${node} could not be read` }
  return read
}

function isLookup<T>(r: NodeNames<T> | NameLookup): r is NameLookup {
  return r.kind !== 'read'
}

function lampName(names: ClusterNames, t: Extract<RuleTarget, { kind: 'lamp' }>): NameLookup {
  const read = nodeRead(names.lamps, t.node)
  if (isLookup(read)) return read
  const lamp = read.items.find((l) => l.cluster_address.adapter === t.adapter && l.cluster_address.lamp === t.lamp)
  return lamp ? { kind: 'named', name: lamp.name } : { kind: 'absent', text: `node ${t.node} has no lamp ${t.lamp}${adapterNote(t.adapter)}` }
}

function adapterNote(adapter: number): string {
  return adapter === DEFAULT_ADAPTER ? '' : ` on adapter ${adapter}`
}

function inputName(names: ClusterNames, t: Extract<RuleTarget, { kind: 'input' }>): NameLookup {
  const read = nodeRead(names.inputs, t.node)
  if (isLookup(read)) return read
  const dev = read.items.find((d) => d.adapter_id === t.adapter && d.short_address === t.device)
  const where = `node ${t.node} has no input device ${t.device}${adapterNote(t.adapter)}`
  if (!dev) return { kind: 'absent', text: where }
  if (!dev.instances.some((i) => i.instance_number === t.instance))
    return { kind: 'absent', text: `input device ${t.device} on node ${t.node} has no instance ${t.instance}` }
  return dev.name === null ? { kind: 'absent', text: `input device ${t.device} on node ${t.node} has no name` } : { kind: 'named', name: dev.name }
}

export function nameOf(names: ClusterNames | null, t: RuleTarget): NameLookup {
  if (names === null) return { kind: 'unread', text: 'the cluster cache is not read yet' }
  switch (t.kind) {
    case 'channel':
      return recordName(names.channels, t.number, 'channel')
    case 'scene':
      return recordName(names.scenes, t.number, 'scene')
    case 'lamp':
      return lampName(names, t)
    case 'input':
      return inputName(names, t)
  }
}

export function addressHints(source: string, names: ClusterNames | null): AddressHint[] {
  return clusterRefs(source).map((ref) => {
    const lookup = nameOf(names, ref.target)
    const stale = lookup.kind === 'named' && ref.comment !== null && ref.comment !== commentName(lookup.name)
    return { ref, lookup, stale }
  })
}

export function hintAt(hints: AddressHint[], row: number, column: number): AddressHint | null {
  return hints.find((h) => h.ref.row === row && column >= h.ref.from && column < h.ref.to) ?? null
}

export function hintText(hint: AddressHint): string {
  const { lookup, ref } = hint
  if (lookup.kind !== 'named') return `Not known: ${lookup.text}.`
  if (!hint.stale) return lookup.name
  return `${lookup.name} — now; the comment says “${ref.comment}”. The rule runs by number.`
}

export function referencedNodes(refs: ClusterRef[], kind: 'lamp' | 'input'): number[] {
  const nodes = refs.flatMap((r) => (r.target.kind === kind ? [r.target.node] : []))
  return [...new Set(nodes)].sort((a, b) => a - b)
}

export function wantsRecords(refs: ClusterRef[]): boolean {
  return refs.some((r) => r.target.kind === 'channel' || r.target.kind === 'scene')
}

export function infoMoved(before: ClusterInfoNode[] | null, after: ClusterInfoNode[]): boolean {
  if (before === null || before.length !== after.length) return true
  return after.some((n, i) => {
    const was = before[i]
    return was.node !== n.node || was.set !== n.set || was.source !== n.source || was.channels !== n.channels || was.scenes !== n.scenes
  })
}

export function lampNamesMoved(before: ClusterLampsNode[] | null, after: ClusterLampsNode[]): number[] {
  const seen = new Map((before ?? []).map((n) => [n.node, n]))
  return after
    .filter((n) => {
      const was = seen.get(n.node)
      return !was || was.info_set !== n.info_set || was.source !== n.source || was.lamps !== n.lamps
    })
    .map((n) => n.node)
}

