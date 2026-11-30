import { useEffect, useRef, useState } from 'preact/hooks'
import { api } from '../api/client'
import type { ClusterInfo, ClusterInfoNode, ClusterInputs, ClusterInputsNode, ClusterLamps, ClusterLampsNode } from '../api/types'
import type { WsEvent } from '../api/ws'
import { clusterStatus } from '../cluster-feed'
import { settle } from '../fresh-source'
import { useLive } from '../hooks'
import { NAMES_FRESH_MS } from '../rule-completion'
import {
  type ClusterNames,
  type ClusterRef,
  infoMoved,
  lampNamesMoved,
  type NodeNames,
  referencedNodes,
  wantsRecords,
} from '../rule-cluster-names'
import { coalesced, movedNodes } from './cluster-inputs-view'

interface Wanted {
  lamps: number[]
  inputs: number[]
  records: boolean
}

interface Frames {
  info: ClusterInfoNode[] | null
  lamps: ClusterLampsNode[] | null
  inputs: ClusterInputsNode[] | null
}

type SetNames = (f: (n: ClusterNames) => ClusterNames) => void

const OWN_INPUT_EVENTS: ReadonlySet<string> = new Set(['InputDeviceChangedEvent', 'DaliInputDeviceLifecycleEvent'])

const EMPTY: ClusterNames = { channels: null, scenes: null, lamps: new Map(), inputs: new Map() }

async function readNodes<T>(nodes: number[], load: (node: number) => Promise<T[]>): Promise<Map<number, NodeNames<T>>> {
  const out = new Map<number, NodeNames<T>>()
  for (const node of nodes) {
    const items = await settle(() => load(node))
    out.set(node, items === null ? { kind: 'failed', items: [] } : { kind: 'read', items })
  }
  return out
}

const loadLamps = async (node: number) => (await api.clusterNodeLamps(node)).lamps
const loadInputs = async (node: number) => (await api.clusterNodeInputs(node)).devices

function wantedOf(refs: ClusterRef[]): Wanted {
  return { lamps: referencedNodes(refs, 'lamp'), inputs: referencedNodes(refs, 'input'), records: wantsRecords(refs) }
}

function unread(names: ClusterNames, want: Wanted): Wanted {
  return {
    lamps: want.lamps.filter((n) => !names.lamps.has(n)),
    inputs: want.inputs.filter((n) => !names.inputs.has(n)),
    records: want.records && names.channels === null,
  }
}

function ownNode(f: Frames): number | null {
  const own = clusterStatus.value?.status.own.node_number
  if (own !== undefined) return own
  return f.lamps?.find((n) => n.source === 'own')?.node ?? f.inputs?.find((n) => n.source === 'own')?.node ?? null
}

function wantedOwn(nodes: number[], f: Frames): number[] {
  const own = ownNode(f)
  return own !== null && nodes.includes(own) ? [own] : []
}

function nameReads(setNames: SetNames) {
  const readRecords = async () => {
    const channels = await settle(() => api.clusterRecords('channel'))
    const scenes = await settle(() => api.clusterRecords('scene'))
    setNames((n) => ({ ...n, channels, scenes }))
  }
  const readLamps = async (nodes: number[]) => {
    if (nodes.length === 0) return
    const got = await readNodes(nodes, loadLamps)
    setNames((n) => ({ ...n, lamps: new Map([...n.lamps, ...got]) }))
  }
  const readInputs = async (nodes: number[]) => {
    if (nodes.length === 0) return
    const got = await readNodes(nodes, loadInputs)
    setNames((n) => ({ ...n, inputs: new Map([...n.inputs, ...got]) }))
  }
  const readWanted = async (want: Wanted) => {
    if (want.records) await readRecords()
    await readLamps(want.lamps)
    await readInputs(want.inputs)
  }
  return { readRecords, readLamps, readInputs, readWanted }
}

type NameReads = ReturnType<typeof nameReads>

function takeFrame(event: WsEvent, w: Wanted, f: Frames, reads: NameReads): void {
  if (event.type === 'ClusterInfo' && event.payload) {
    const after = (event.payload as ClusterInfo).nodes
    if (infoMoved(f.info, after) && w.records) void reads.readRecords()
    f.info = after
  } else if (event.type === 'ClusterLamps' && event.payload) {
    const after = (event.payload as ClusterLamps).nodes
    void reads.readLamps(lampNamesMoved(f.lamps, after).filter((n) => w.lamps.includes(n)))
    f.lamps = after
  } else if (event.type === 'ClusterInputs' && event.payload) {
    const after = (event.payload as ClusterInputs).nodes
    void reads.readInputs(movedNodes(f.inputs, after).filter((n) => w.inputs.includes(n)))
    f.inputs = after
  }
}

function useOwnRefresh(wantRef: { current: Wanted }, frames: { current: Frames }, reads: NameReads) {
  const ownRead = useRef(
    coalesced(async () => {
      await reads.readLamps(wantedOwn(wantRef.current.lamps, frames.current))
      await reads.readInputs(wantedOwn(wantRef.current.inputs, frames.current))
    }),
  ).current
  const ownInputs = useRef(coalesced(() => reads.readInputs(wantedOwn(wantRef.current.inputs, frames.current)))).current
  const lastAt = useRef(0)
  const refresh = () => {
    const now = Date.now()
    if (now - lastAt.current < NAMES_FRESH_MS) return
    lastAt.current = now
    ownRead()
  }
  return { refresh, ownInputs }
}

export function useClusterNames(refs: ClusterRef[]): { names: ClusterNames; refreshOwn: () => void } {
  const [names, setNames] = useState<ClusterNames>(EMPTY)
  const want = wantedOf(refs)
  const wantRef = useRef(want)
  wantRef.current = want
  const frames = useRef<Frames>({ info: null, lamps: null, inputs: null })
  const reads = useRef(nameReads(setNames)).current
  const own = useOwnRefresh(wantRef, frames, reads)
  const onEvent = (event: WsEvent): boolean => {
    if (OWN_INPUT_EVENTS.has(event.type)) own.ownInputs()
    else takeFrame(event, wantRef.current, frames.current, reads)
    return true
  }
  useLive(() => reads.readWanted(wantRef.current), ['cluster', 'input'], { onEvent })
  const key = `${want.lamps}|${want.inputs}|${want.records}`
  const firstKey = useRef(key)
  useEffect(() => {
    if (key !== firstKey.current) void reads.readWanted(unread(names, want))
  }, [key])
  return { names, refreshOwn: own.refresh }
}
