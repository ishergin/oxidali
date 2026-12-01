import { useEffect, useRef, useState } from 'preact/hooks'
import { api, ApiError } from '../api/client'
import type { ClusterInfo, ClusterInfoNode, ClusterInputs, ClusterInputsNode, ClusterLamps, ClusterLampsNode } from '../api/types'
import { connection, type WsEvent } from '../api/ws'
import { clusterStatus } from '../cluster-feed'
import { settle } from '../fresh-source'
import { RECONCILE_MS, useLive } from '../hooks'
import { NAMES_FRESH_MS } from '../rule-completion'
import {
  type ClusterNames,
  type ClusterRef,
  infoMoved,
  lampNamesMoved,
  type NodeNames,
  referencedNodes,
  unreadOf,
  type Wanted,
  wantsRecords,
} from '../rule-cluster-names'
import {
  freshGate,
  type NameLoaders,
  type NameQueue,
  type NameReads,
  nameReads,
  type NodeKind,
  reconcileWant,
  type SetNames,
} from '../rule-name-reads'
import { movedNodes, OWN_DEVICE_TYPES } from './cluster-inputs-view'

interface Frames {
  info: ClusterInfoNode[] | null
  lamps: ClusterLampsNode[] | null
  inputs: ClusterInputsNode[] | null
}

const HTTP_NOT_FOUND = 404
const EMPTY: ClusterNames = { channels: null, scenes: null, lamps: new Map(), inputs: new Map() }
const NODE_LOADERS: Record<NodeKind, (node: number) => Promise<unknown[]>> = {
  lamps: async (node) => (await api.clusterNodeLamps(node)).lamps,
  inputs: async (node) => (await api.clusterNodeInputs(node)).devices,
}

async function readNode(kind: NodeKind, node: number): Promise<NodeNames<never>> {
  try {
    return { kind: 'read', items: (await NODE_LOADERS[kind](node)) as never[] }
  } catch (e) {
    return { kind: e instanceof ApiError && e.status === HTTP_NOT_FOUND ? 'absent' : 'failed', items: [] }
  }
}

const LOADERS: NameLoaders = {
  records: (kind) => settle(() => api.clusterRecords(kind)),
  node: readNode,
}

function wantedOf(refs: ClusterRef[]): Wanted {
  return { lamps: referencedNodes(refs, 'lamp'), inputs: referencedNodes(refs, 'input'), records: wantsRecords(refs) }
}

function ownNode(f: Frames): number | null {
  const own = clusterStatus.value?.status.own.node_number
  if (own !== undefined) return own
  return f.lamps?.find((n) => n.source === 'own')?.node ?? f.inputs?.find((n) => n.source === 'own')?.node ?? null
}

function nodesMoved(kind: NodeKind, moved: number[], wanted: number[], reads: NameReads): void {
  moved.filter((n) => wanted.includes(n)).forEach((n) => reads.node(kind, n))
  reads.forget(kind, moved.filter((n) => !wanted.includes(n)))
}

function takeFrame(event: WsEvent, w: Wanted, f: Frames, reads: NameReads): void {
  if (event.type === 'ClusterInfo' && event.payload) {
    const after = (event.payload as ClusterInfo).nodes
    if (f.info !== null && infoMoved(f.info, after)) {
      if (w.records) reads.records()
      else reads.forgetRecords()
    }
    f.info = after
  } else if (event.type === 'ClusterLamps' && event.payload) {
    const after = (event.payload as ClusterLamps).nodes
    if (f.lamps !== null) nodesMoved('lamps', lampNamesMoved(f.lamps, after), w.lamps, reads)
    f.lamps = after
  } else if (event.type === 'ClusterInputs' && event.payload) {
    const after = (event.payload as ClusterInputs).nodes
    if (f.inputs !== null) nodesMoved('inputs', movedNodes(f.inputs, after), w.inputs, reads)
    f.inputs = after
  }
}

function ownReads(wantRef: { current: Wanted }, frames: { current: Frames }, reads: NameReads) {
  const ownInputs = () => {
    const own = ownNode(frames.current)
    if (own !== null && wantRef.current.inputs.includes(own)) reads.node('inputs', own)
  }
  const sweep = () => {
    const own = ownNode(frames.current)
    if (wantRef.current.records) reads.records()
    if (own !== null && wantRef.current.lamps.includes(own)) reads.node('lamps', own)
    ownInputs()
  }
  return { sweep, ownInputs }
}

function useNameReads(setNames: SetNames, queue: NameQueue): NameReads {
  const live = useRef(true)
  const readsRef = useRef<NameReads | null>(null)
  readsRef.current ??= nameReads(setNames, queue, LOADERS, () => live.current)
  useEffect(() => () => void (live.current = false), [])
  return readsRef.current
}

export function useClusterNames(refs: ClusterRef[], queue: NameQueue): { names: ClusterNames; refreshOwn: () => void } {
  const [names, setNames] = useState<ClusterNames>(EMPTY)
  const namesRef = useRef(names)
  namesRef.current = names
  const want = wantedOf(refs)
  const wantRef = useRef(want)
  wantRef.current = want
  const frames = useRef<Frames>({ info: null, lamps: null, inputs: null })
  const reads = useNameReads(setNames, queue)
  const [reconcileFresh] = useState(() => freshGate(Date.now, NAMES_FRESH_MS))
  const [focusFresh] = useState(() => freshGate(Date.now, NAMES_FRESH_MS))
  const own = ownReads(wantRef, frames, reads)
  const onEvent = (event: WsEvent): boolean => {
    if (OWN_DEVICE_TYPES.has(event.type)) own.ownInputs()
    else takeFrame(event, wantRef.current, frames.current, reads)
    return true
  }
  const reconcile = async () => {
    if (!reconcileFresh()) return
    reads.wanted(reconcileWant(namesRef.current, wantRef.current, connection.value === 'live'))
    own.sweep()
  }
  useLive(reconcile, ['cluster', 'input'], { onEvent, intervalMs: RECONCILE_MS })
  const key = `${want.lamps}|${want.inputs}|${want.records}`
  const firstKey = useRef(key)
  useEffect(() => {
    if (key !== firstKey.current) reads.wanted(unreadOf(names, want))
  }, [key])
  const refreshOwn = () => {
    if (focusFresh()) own.sweep()
  }
  return { names, refreshOwn }
}
