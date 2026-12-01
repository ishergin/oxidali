import { useEffect, useRef, useState } from 'preact/hooks'
import { api, ApiError } from '../api/client'
import type { ClusterInfo, ClusterInfoNode, ClusterInputs, ClusterInputsNode, ClusterLamps, ClusterLampsNode, ClusterRecord } from '../api/types'
import { connection, type WsEvent } from '../api/ws'
import { clusterStatus } from '../cluster-feed'
import { settle } from '../fresh-source'
import { RECONCILE_MS, useLive } from '../hooks'
import { NAMES_FRESH_MS } from '../rule-completion'
import {
  type ClusterNames,
  type ClusterRef,
  type Enqueue,
  infoMoved,
  lampNamesMoved,
  type NodeNames,
  type RecordsRead,
  referencedNodes,
  serialQueue,
  unreadOf,
  type Wanted,
  wantsRecords,
} from '../rule-cluster-names'
import { movedNodes, OWN_DEVICE_TYPES } from './cluster-inputs-view'

interface Frames {
  info: ClusterInfoNode[] | null
  lamps: ClusterLampsNode[] | null
  inputs: ClusterInputsNode[] | null
}

type SetNames = (f: (n: ClusterNames) => ClusterNames) => void
type NodeKind = 'lamps' | 'inputs'

const HTTP_NOT_FOUND = 404
const RECORDS_KEY = 'records'
const EMPTY: ClusterNames = { channels: null, scenes: null, lamps: new Map(), inputs: new Map() }
const LOADERS: Record<NodeKind, (node: number) => Promise<unknown[]>> = {
  lamps: async (node) => (await api.clusterNodeLamps(node)).lamps,
  inputs: async (node) => (await api.clusterNodeInputs(node)).devices,
}

async function readNode(kind: NodeKind, node: number): Promise<NodeNames<never>> {
  try {
    return { kind: 'read', items: (await LOADERS[kind](node)) as never[] }
  } catch (e) {
    return { kind: e instanceof ApiError && e.status === HTTP_NOT_FOUND ? 'absent' : 'failed', items: [] }
  }
}

function wantedOf(refs: ClusterRef[]): Wanted {
  return { lamps: referencedNodes(refs, 'lamp'), inputs: referencedNodes(refs, 'input'), records: wantsRecords(refs) }
}

function ownNode(f: Frames): number | null {
  const own = clusterStatus.value?.status.own.node_number
  if (own !== undefined) return own
  return f.lamps?.find((n) => n.source === 'own')?.node ?? f.inputs?.find((n) => n.source === 'own')?.node ?? null
}

function keptRecords(got: ClusterRecord[] | null, before: RecordsRead): RecordsRead {
  return got ?? (Array.isArray(before) ? before : 'failed')
}

function nameReads(setNames: SetNames, enqueue: Enqueue) {
  const epochs = new Map<string, number>()
  const epochOf = (key: string) => epochs.get(key) ?? 0
  const bump = (key: string) => epochs.set(key, epochOf(key) + 1)
  const read = (key: string, task: (current: () => boolean) => Promise<void>) =>
    enqueue(key, async () => {
      const at = epochOf(key)
      await task(() => epochOf(key) === at)
    })
  const records = () =>
    read(RECORDS_KEY, async (current) => {
      const channels = await settle(() => api.clusterRecords('channel'))
      const scenes = await settle(() => api.clusterRecords('scene'))
      if (current()) setNames((n) => ({ ...n, channels: keptRecords(channels, n.channels), scenes: keptRecords(scenes, n.scenes) }))
    })
  const node = (kind: NodeKind, n: number) =>
    read(`${kind}:${n}`, async (current) => {
      const got = await readNode(kind, n)
      if (current()) setNames((now) => ({ ...now, [kind]: new Map(now[kind] as Map<number, NodeNames<never>>).set(n, got) }))
    })
  const forget = (kind: NodeKind, nodes: number[]) => {
    if (nodes.length === 0) return
    nodes.forEach((n) => bump(`${kind}:${n}`))
    setNames((now) => {
      const map = new Map(now[kind] as Map<number, NodeNames<never>>)
      nodes.forEach((n) => map.delete(n))
      return { ...now, [kind]: map }
    })
  }
  const forgetRecords = () => {
    bump(RECORDS_KEY)
    setNames((now) => ({ ...now, channels: null, scenes: null }))
  }
  const wanted = (want: Wanted) => {
    if (want.records) records()
    want.lamps.forEach((n) => node('lamps', n))
    want.inputs.forEach((n) => node('inputs', n))
  }
  return { records, node, forget, forgetRecords, wanted }
}

type NameReads = ReturnType<typeof nameReads>

function stoppable(enqueue: Enqueue, live: { current: boolean }): Enqueue {
  return (key, task) => enqueue(key, async () => (live.current ? task() : undefined))
}

function nodesMoved(kind: NodeKind, moved: number[], wanted: number[], reads: NameReads): void {
  moved.filter((n) => wanted.includes(n)).forEach((n) => reads.node(kind, n))
  reads.forget(kind, moved.filter((n) => !wanted.includes(n)))
}

function takeFrame(event: WsEvent, w: Wanted, f: Frames, reads: NameReads): void {
  if (event.type === 'ClusterInfo' && event.payload) {
    const after = (event.payload as ClusterInfo).nodes
    if (infoMoved(f.info, after)) {
      if (w.records) reads.records()
      else reads.forgetRecords()
    }
    f.info = after
  } else if (event.type === 'ClusterLamps' && event.payload) {
    const after = (event.payload as ClusterLamps).nodes
    nodesMoved('lamps', lampNamesMoved(f.lamps, after), w.lamps, reads)
    f.lamps = after
  } else if (event.type === 'ClusterInputs' && event.payload) {
    const after = (event.payload as ClusterInputs).nodes
    nodesMoved('inputs', movedNodes(f.inputs, after), w.inputs, reads)
    f.inputs = after
  }
}

function useOwnRefresh(wantRef: { current: Wanted }, frames: { current: Frames }, reads: NameReads) {
  const lastAt = useRef(0)
  const ownInputs = () => {
    const own = ownNode(frames.current)
    if (own !== null && wantRef.current.inputs.includes(own)) reads.node('inputs', own)
  }
  const sweep = () => {
    lastAt.current = Date.now()
    const own = ownNode(frames.current)
    if (wantRef.current.records) reads.records()
    if (own !== null && wantRef.current.lamps.includes(own)) reads.node('lamps', own)
    ownInputs()
  }
  const refresh = () => {
    const now = Date.now()
    if (now - lastAt.current < NAMES_FRESH_MS) return
    sweep()
  }
  return { refresh, sweep, ownInputs }
}

export function useClusterNames(refs: ClusterRef[]): { names: ClusterNames; refreshOwn: () => void } {
  const [names, setNames] = useState<ClusterNames>(EMPTY)
  const namesRef = useRef(names)
  namesRef.current = names
  const want = wantedOf(refs)
  const wantRef = useRef(want)
  wantRef.current = want
  const frames = useRef<Frames>({ info: null, lamps: null, inputs: null })
  const live = useRef(true)
  const readsRef = useRef<NameReads | null>(null)
  readsRef.current ??= nameReads((f) => { if (live.current) setNames(f) }, stoppable(serialQueue(), live))
  const reads = readsRef.current
  useEffect(() => () => void (live.current = false), [])
  const own = useOwnRefresh(wantRef, frames, reads)
  const onEvent = (event: WsEvent): boolean => {
    if (OWN_DEVICE_TYPES.has(event.type)) own.ownInputs()
    else takeFrame(event, wantRef.current, frames.current, reads)
    return true
  }
  const reconcile = async () => {
    const framesCarry = connection.value === 'live'
    reads.wanted(framesCarry ? unreadOf(namesRef.current, wantRef.current) : wantRef.current)
    own.sweep()
  }
  useLive(reconcile, ['cluster', 'input'], { onEvent, intervalMs: RECONCILE_MS })
  const key = `${want.lamps}|${want.inputs}|${want.records}`
  const firstKey = useRef(key)
  useEffect(() => {
    if (key !== firstKey.current) reads.wanted(unreadOf(names, want))
  }, [key])
  return { names, refreshOwn: own.refresh }
}
