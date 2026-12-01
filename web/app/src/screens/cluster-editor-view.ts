import type { ClusterGroupMap, ClusterLamp, ClusterNodePart, ClusterRecord } from '../api/types.js'
import { ADAPTER } from '../format.js'
import {
  type Draft,
  type LocalInfo,
  chooseAuto,
  editLamps,
  editsInPlace,
  keyNode,
  lampsShown,
  nodePartOf,
  partKey,
  partShown,
  recordLabel,
} from './cluster-records.js'
import { lampAddress } from './cluster-lamps-view.js'

export const GROUPS_PER_BUS = 16

export type PickState = 'in' | 'other' | 'free' | 'unbound' | 'not_shared'

export interface PickRow {
  id: number
  address: string
  name: string
  state: PickState
  also: string
}

export function channelsText(lamp: ClusterLamp, except: number, nameOf: (n: number) => string): string {
  const others = lamp.channels.filter((c) => c.number !== except)
  return others.map((c) => `${recordLabel('channel', c.number)}${nameOf(c.number) ? ` ${nameOf(c.number)}` : ''}`).join(', ')
}

export function offered(row: PickRow): boolean {
  return row.state !== 'in' && row.state !== 'unbound' && row.state !== 'not_shared'
}

export function pickRows(lamps: ClusterLamp[], number: number, shown: number[], nameOf: (n: number) => string): PickRow[] {
  return lamps
    .filter((l) => l.cluster_address.adapter === ADAPTER)
    .map((l) => {
      const id = l.cluster_address.lamp
      const address = lampAddress(l.cluster_address.node, ADAPTER, id)
      const name = l.name ?? ''
      if (!l.bound) {
        const why = `not bound to a device on node ${l.cluster_address.node}: bound on its Virtual lamps screen`
        return { id, address, name, state: 'unbound' as const, also: why }
      }
      if (shown.includes(id)) return { id, address, name, state: 'in' as const, also: 'in this channel' }
      if (l.source !== 'own' && !l.shared) {
        const why = `not a cluster lamp of node ${l.cluster_address.node}: made one on its Virtual lamps screen`
        return { id, address, name, state: 'not_shared' as const, also: why }
      }
      const others = channelsText(l, number, nameOf)
      if (others) return { id, address, name, state: 'other' as const, also: `also ${others} · costs node ${l.cluster_address.node} one more group` }
      return { id, address, name, state: 'free' as const, also: '' }
    })
    .sort((a, b) => a.id - b.id)
}

export function pickMatches(row: PickRow, query: string): boolean {
  const q = query.trim().toLowerCase()
  if (q === '') return true
  return row.name.toLowerCase().includes(q) || row.address.toLowerCase().split('·').some((p) => p === q) || row.address.toLowerCase() === q
}

export function draftedTakes(draft: Draft, node: number, parts: ClusterNodePart[], records: ClusterRecord[]): number {
  return Object.entries(draft.parts).filter(([key, state]) => {
    if (!state.auto || keyNode(key) !== node) return false
    const rec = records.find((r) => key.startsWith(`channel:${r.number}:`))
    return !rec || !nodePartOf(rec, parts, node)?.taken
  }).length
}

export function freeGroups(map: ClusterGroupMap | null, drafted: number): number | null {
  const adapter = map?.adapters.find((a) => a.adapter_id === ADAPTER)
  if (!adapter) return null
  return Math.max(0, GROUPS_PER_BUS - adapter.occupied.length - drafted)
}

export function freeText(node: number, free: number | null): string {
  if (free === null) return `node ${node}'s free groups not read`
  return `${free} of ${GROUPS_PER_BUS} groups free on node ${node}`
}

export function groupLocals(map: ClusterGroupMap | null): LocalInfo[] {
  const adapter = map?.adapters.find((a) => a.adapter_id === ADAPTER)
  if (!adapter) return []
  const name = (g: number) => adapter.names.find((n) => n.group_id === g)?.name ?? ''
  return [...adapter.occupied].sort((a, b) => a - b).map((g) => ({ id: g, name: name(g), members: null }))
}

export interface AddPlan {
  draft: Draft
  added: string[]
  skipped: string[]
}

export interface AddCtx {
  rec: ClusterRecord
  parts: ClusterNodePart[]
  silent: (node: number) => boolean
}

function addOnNode(draft: Draft, node: number, ids: number[], c: AddCtx): { draft: Draft; skip: string | null } {
  const key = partKey('channel', c.rec, node)
  const server = nodePartOf(c.rec, c.parts, node)
  const label = recordLabel('channel', c.rec.number)
  if (c.silent(node)) return { draft, skip: `node ${node} is silent: its lamps can be added when it answers again` }
  const shown = partShown(draft, key, server)
  const inPlace = editsInPlace(shown, server)
  if (!inPlace && !shown.auto && shown.local !== null)
    return { draft, skip: `node ${node}'s part of ${label} is a group chosen in this draft: its lamps are that group's` }
  const base = inPlace || shown.auto ? draft : chooseAuto(draft, key, server)
  return { draft: editLamps(base, key, server, (now) => [...now, ...ids]), skip: null }
}

export function addToChannel(draft: Draft, lamps: ClusterLamp[], c: AddCtx): AddPlan {
  const out: AddPlan = { draft, added: [], skipped: [] }
  const byNode = new Map<number, ClusterLamp[]>()
  for (const l of lamps) {
    const a = l.cluster_address
    const address = lampAddress(a.node, a.adapter, a.lamp)
    if (a.adapter !== ADAPTER) out.skipped.push(`${address}: only adapter 0's lamps join a channel`)
    else if (!l.bound) out.skipped.push(`${address}: not bound to a device`)
    else byNode.set(a.node, [...(byNode.get(a.node) ?? []), l])
  }
  for (const [node, list] of [...byNode].sort((a, b) => a[0] - b[0])) {
    const key = partKey('channel', c.rec, node)
    const already = lampsShown(out.draft, key, nodePartOf(c.rec, c.parts, node))
    const fresh = list.filter((l) => !already.includes(l.cluster_address.lamp))
    list.filter((l) => already.includes(l.cluster_address.lamp)).forEach((l) => out.skipped.push(`${lampAddress(node, 0, l.cluster_address.lamp)}: already in ${recordLabel('channel', c.rec.number)}`))
    if (fresh.length === 0) continue
    const { draft: next, skip } = addOnNode(out.draft, node, fresh.map((l) => l.cluster_address.lamp), c)
    if (skip) fresh.forEach((l) => out.skipped.push(`${lampAddress(node, 0, l.cluster_address.lamp)}: ${skip}`))
    else fresh.forEach((l) => out.added.push(lampAddress(node, 0, l.cluster_address.lamp)))
    out.draft = next
  }
  return out
}

export type ChipMark = 'written' | 'waiting' | 'leaving' | 'add' | 'remove'

export interface Chip {
  id: number
  mark: ChipMark
}

export function lampChips(server: ClusterNodePart | null, shown: number[], auto: boolean): Chip[] {
  const marks = new Map((auto && !server?.taken ? [] : server?.lamps ?? []).map((m) => [m.virtual_lamp_id, m.mark]))
  const ids = new Set([...shown, ...marks.keys()])
  return [...ids]
    .sort((a, b) => a - b)
    .map((id) => {
      const mark = marks.get(id)
      const want = shown.includes(id)
      if (mark === undefined) return { id, mark: 'add' as const }
      if (mark === 'leaving') return { id, mark: want ? ('add' as const) : ('leaving' as const) }
      return { id, mark: want ? mark : ('remove' as const) }
    })
}
