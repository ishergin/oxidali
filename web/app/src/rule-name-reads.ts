import type {
  ClusterInfo,
  ClusterInfoNode,
  ClusterInputs,
  ClusterInputsNode,
  ClusterLamps,
  ClusterLampsNode,
  ClusterRecord,
} from './api/types.js'
import {
  type ClusterNames,
  infoMoved,
  lampNamesMoved,
  type NodeNames,
  type RecordsRead,
  unreadOf,
  type Wanted,
} from './rule-cluster-names.js'
import { movedNodes } from './screens/cluster-inputs-view.js'

export type NodeKind = 'lamps' | 'inputs'
export type RecordKind = 'channel' | 'scene'
export type SetNames = (f: (n: ClusterNames) => ClusterNames) => void

export interface NameQueue {
  enqueue(key: string, task: () => Promise<void>, requests?: number): void
  shared<T>(key: string, task: () => Promise<T>, requests?: number): Promise<T>
  run<T>(task: () => Promise<T>, requests?: number): Promise<T>
  drop(key: string): void
  stop(): void
}

export interface Frames {
  info: ClusterInfoNode[] | null
  lamps: ClusterLampsNode[] | null
  inputs: ClusterInputsNode[] | null
}

export interface ClusterFrame {
  type: string
  payload?: unknown
}

export interface NameLoaders {
  records(kind: RecordKind): Promise<ClusterRecord[] | null>
  node(kind: NodeKind, node: number): Promise<NodeNames<never>>
}

const RECORDS_KEY = 'records'

export const QUEUE_STOPPED = 'name reads stopped'
export const READ_DROPPED = 'name read dropped'
export const READ_TIMED_OUT = 'name read timed out'
export const READ_TIMEOUT_MS = 15_000

export function within<T>(task: Promise<T>, timeoutMs: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(READ_TIMED_OUT)), timeoutMs)
  })
  return Promise.race([task, late]).finally(() => clearTimeout(timer))
}

export function nameQueue(timeoutMs: number = READ_TIMEOUT_MS): NameQueue {
  const waiting = new Map<string, Promise<unknown>>()
  let tail: Promise<unknown> = Promise.resolve()
  let stopped = false
  const run = <T>(task: () => Promise<T>, requests = 1): Promise<T> => {
    const budgetMs = requests * timeoutMs
    const done = tail.then(() => (stopped ? Promise.reject(new Error(QUEUE_STOPPED)) : within(task(), budgetMs)))
    tail = done.catch(() => undefined)
    return done
  }
  const shared = <T>(key: string, task: () => Promise<T>, requests = 1): Promise<T> => {
    const held = waiting.get(key)
    if (held !== undefined) return held as Promise<T>
    const done: Promise<T> = run(async () => {
      if (waiting.get(key) !== done) throw new Error(READ_DROPPED)
      waiting.delete(key)
      return task()
    }, requests)
    waiting.set(key, done)
    return done
  }
  const enqueue = (key: string, task: () => Promise<void>, requests = 1) => {
    if (waiting.has(key)) return
    void shared(key, task, requests).catch(() => undefined)
  }
  return { enqueue, shared, run, drop: (key) => void waiting.delete(key), stop: () => void (stopped = true) }
}

export function freshGate(now: () => number, freshMs: number): () => boolean {
  let lastAt: number | null = null
  return () => {
    const at = now()
    if (lastAt !== null && at - lastAt < freshMs) return false
    lastAt = at
    return true
  }
}

export function reconcileWant(names: ClusterNames, want: Wanted, framesCarry: boolean): Wanted {
  return framesCarry ? unreadOf(names, want) : want
}

export function wantsNothing(want: Wanted): boolean {
  return !want.records && want.lamps.length === 0 && want.inputs.length === 0
}

export interface ReconcilePlan {
  run: boolean
  framesCarry: boolean
}

export function reconcileGate(fresh: () => boolean) {
  let gap = false
  const lost = () => void (gap = true)
  const plan = (live: boolean): ReconcilePlan => {
    if (!live) {
      gap = true
      return { run: fresh(), framesCarry: false }
    }
    if (!gap) return { run: fresh(), framesCarry: true }
    gap = false
    fresh()
    return { run: true, framesCarry: false }
  }
  return { lost, plan }
}

function keptRecords(got: ClusterRecord[] | null, before: RecordsRead): RecordsRead {
  return got ?? (Array.isArray(before) ? before : 'failed')
}

const RECORD_KINDS = 2

export function nameReads(
  setNames: SetNames,
  queue: NameQueue,
  load: NameLoaders,
  live: () => boolean,
  timeoutMs: number = READ_TIMEOUT_MS,
) {
  const epochs = new Map<string, number>()
  const epochOf = (key: string) => epochs.get(key) ?? 0
  const bump = (key: string) => {
    epochs.set(key, epochOf(key) + 1)
    return epochOf(key)
  }
  const flying = new Set<string>()
  const read = (key: string, requests: number, task: (current: () => boolean) => Promise<void>) =>
    queue.enqueue(key, async () => {
      if (!live()) return
      const at = bump(key)
      flying.add(key)
      try {
        await within(task(() => live() && epochOf(key) === at), requests * timeoutMs)
      } catch {
        bump(key)
      } finally {
        flying.delete(key)
      }
    }, requests)
  const records = () =>
    read(RECORDS_KEY, RECORD_KINDS, async (current) => {
      const channels = await load.records('channel')
      const scenes = await load.records('scene')
      if (current()) setNames((n) => ({ ...n, channels: keptRecords(channels, n.channels), scenes: keptRecords(scenes, n.scenes) }))
    })
  const node = (kind: NodeKind, n: number) =>
    read(`${kind}:${n}`, 1, async (current) => {
      const got = await load.node(kind, n)
      if (current()) setNames((now) => ({ ...now, [kind]: new Map(now[kind] as Map<number, NodeNames<never>>).set(n, got) }))
    })
  const forget = (kind: NodeKind, nodes: number[]) => {
    if (nodes.length === 0) return
    nodes.forEach((n) => {
      bump(`${kind}:${n}`)
      queue.drop(`${kind}:${n}`)
    })
    setNames((now) => {
      const map = new Map(now[kind] as Map<number, NodeNames<never>>)
      nodes.forEach((n) => map.delete(n))
      return { ...now, [kind]: map }
    })
  }
  const forgetRecords = () => {
    bump(RECORDS_KEY)
    queue.drop(RECORDS_KEY)
    setNames((now) => ({ ...now, channels: null, scenes: null }))
  }
  const unread = (kind: NodeKind, nodes: number[]) =>
    nodes.filter((n) => !flying.has(`${kind}:${n}`)).forEach((n) => node(kind, n))
  const wanted = (want: Wanted) => {
    if (want.records && !flying.has(RECORDS_KEY)) records()
    unread('lamps', want.lamps)
    unread('inputs', want.inputs)
  }
  return { records, node, forget, forgetRecords, wanted }
}

export type NameReads = ReturnType<typeof nameReads>

function nodesMoved(kind: NodeKind, moved: number[], wanted: number[], reads: NameReads): void {
  moved.filter((n) => wanted.includes(n)).forEach((n) => reads.node(kind, n))
  reads.forget(kind, moved.filter((n) => !wanted.includes(n)))
}

export function takeFrame(event: ClusterFrame, w: Wanted, f: Frames, reads: NameReads): void {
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
