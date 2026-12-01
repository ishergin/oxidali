import type { ClusterRecord } from './api/types.js'
import { type ClusterNames, type NodeNames, type RecordsRead, unreadOf, type Wanted } from './rule-cluster-names.js'

export type NodeKind = 'lamps' | 'inputs'
export type RecordKind = 'channel' | 'scene'
export type SetNames = (f: (n: ClusterNames) => ClusterNames) => void

export interface NameQueue {
  enqueue(key: string, task: () => Promise<void>): void
  shared<T>(key: string, task: () => Promise<T>): Promise<T>
  run<T>(task: () => Promise<T>): Promise<T>
  stop(): void
}

export interface NameLoaders {
  records(kind: RecordKind): Promise<ClusterRecord[] | null>
  node(kind: NodeKind, node: number): Promise<NodeNames<never>>
}

const RECORDS_KEY = 'records'

export const QUEUE_STOPPED = 'name reads stopped'

export function nameQueue(): NameQueue {
  const waiting = new Map<string, Promise<unknown>>()
  let tail: Promise<unknown> = Promise.resolve()
  let stopped = false
  const run = <T>(task: () => Promise<T>): Promise<T> => {
    const done = tail.then(() => (stopped ? Promise.reject(new Error(QUEUE_STOPPED)) : task()))
    tail = done.catch(() => undefined)
    return done
  }
  const shared = <T>(key: string, task: () => Promise<T>): Promise<T> => {
    const held = waiting.get(key)
    if (held !== undefined) return held as Promise<T>
    const done = run(async () => {
      waiting.delete(key)
      return task()
    })
    waiting.set(key, done)
    return done
  }
  const enqueue = (key: string, task: () => Promise<void>) => {
    if (waiting.has(key)) return
    void shared(key, task).catch(() => undefined)
  }
  return { enqueue, shared, run, stop: () => void (stopped = true) }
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

function keptRecords(got: ClusterRecord[] | null, before: RecordsRead): RecordsRead {
  return got ?? (Array.isArray(before) ? before : 'failed')
}

export function nameReads(setNames: SetNames, queue: NameQueue, load: NameLoaders, live: () => boolean) {
  const epochs = new Map<string, number>()
  const epochOf = (key: string) => epochs.get(key) ?? 0
  const bump = (key: string) => epochs.set(key, epochOf(key) + 1)
  const read = (key: string, task: (current: () => boolean) => Promise<void>) =>
    queue.enqueue(key, async () => {
      if (!live()) return
      const at = epochOf(key)
      await task(() => live() && epochOf(key) === at)
    })
  const records = () =>
    read(RECORDS_KEY, async (current) => {
      const channels = await load.records('channel')
      const scenes = await load.records('scene')
      if (current()) setNames((n) => ({ ...n, channels: keptRecords(channels, n.channels), scenes: keptRecords(scenes, n.scenes) }))
    })
  const node = (kind: NodeKind, n: number) =>
    read(`${kind}:${n}`, async (current) => {
      const got = await load.node(kind, n)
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

export type NameReads = ReturnType<typeof nameReads>
