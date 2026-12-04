import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterLamp, ClusterRecord } from '../src/api/types.js'
import type { ClusterNames, NodeNames } from '../src/rule-cluster-names.js'
import {
  type Frames,
  freshGate,
  nameQueue,
  QUEUE_STOPPED,
  READ_TIMED_OUT,
  type NameLoaders,
  nameReads,
  type NodeKind,
  reconcileGate,
  reconcileWant,
  takeFrame,
  wantsNothing,
} from '../src/rule-name-reads.js'
import { CH2, CS0, lamp } from './cluster-fixtures.js'

const EMPTY: ClusterNames = { channels: null, scenes: null, lamps: new Map(), inputs: new Map() }

const tick = () => new Promise((r) => setTimeout(r, 0))

interface Gate {
  open(): void
  wait: Promise<void>
}

function gate(): Gate {
  let open = () => undefined as void
  const wait = new Promise<void>((r) => (open = r))
  return { open, wait }
}

function store() {
  let names = EMPTY
  const setNames = (f: (n: ClusterNames) => ClusterNames) => {
    names = f(names)
  }
  return { setNames, get: () => names }
}

function loaders(nodeAnswer: (kind: NodeKind, n: number) => Promise<NodeNames<never>>, log: string[] = []): NameLoaders {
  return {
    records: async (kind) => {
      log.push(kind)
      return (kind === 'channel' ? [CH2] : [CS0]) as ClusterRecord[]
    },
    node: (kind, n) => {
      log.push(`${kind}:${n}`)
      return nodeAnswer(kind, n)
    },
  }
}

const lampsOf = (name: string) => ({ kind: 'read', items: [lamp(1, 6, { name })] }) as unknown as NodeNames<never>

test('name reads run one at a time, and a read already waiting is not queued twice', async () => {
  const queue = nameQueue()
  const log: string[] = []
  let running = 0
  let most = 0
  const task = (key: string) => async () => {
    running += 1
    most = Math.max(most, running)
    log.push(key)
    await new Promise((r) => setTimeout(r, 1))
    running -= 1
  }
  queue.enqueue('a', task('a'))
  queue.enqueue('b', task('b'))
  queue.enqueue('b', task('b again'))
  queue.enqueue('c', async () => {
    log.push('c')
    throw new Error('refused')
  })
  queue.enqueue('a', task('a skipped'))
  await tick()
  queue.enqueue('a', task('a again'))
  await new Promise((r) => setTimeout(r, 30))
  assert.deepEqual(log, ['a', 'b', 'c', 'a again'])
  assert.equal(most, 1)
})

test('the registry names and the cluster names share the one queue', async () => {
  const queue = nameQueue()
  const held = gate()
  const log: string[] = []
  const registry = queue.run(async () => {
    log.push('registry start')
    await held.wait
    log.push('registry end')
    return 'registry'
  })
  const names = store()
  const reads = nameReads(names.setNames, queue, loaders(async () => lampsOf('Стол'), log), () => true)
  reads.node('lamps', 1)
  await tick()
  assert.deepEqual(log, ['registry start'])
  held.open()
  assert.equal(await registry, 'registry')
  await tick()
  assert.deepEqual(log, ['registry start', 'registry end', 'lamps:1'])
  const failed = queue.run(async () => {
    throw new Error('refused')
  })
  await assert.rejects(failed)
  assert.equal(await queue.run(async () => 'after'), 'after')
})

test('a read that started before its node was forgotten does not land', async () => {
  const queue = nameQueue()
  const names = store()
  const answer = gate()
  let first = true
  const reads = nameReads(
    names.setNames,
    queue,
    loaders(async () => {
      if (first) {
        first = false
        await answer.wait
        return lampsOf('Old')
      }
      return lampsOf('New')
    }),
    () => true,
  )
  reads.node('lamps', 1)
  await tick()
  reads.forget('lamps', [1])
  answer.open()
  await tick()
  await tick()
  assert.equal(names.get().lamps.get(1), undefined)
  reads.node('lamps', 1)
  await tick()
  await tick()
  assert.equal((names.get().lamps.get(1)?.items[0] as unknown as ClusterLamp).name, 'New')
})

test('a forgotten record read does not land either', async () => {
  const queue = nameQueue()
  const names = store()
  const answer = gate()
  const load: NameLoaders = {
    records: async (kind) => {
      await answer.wait
      return (kind === 'channel' ? [CH2] : [CS0]) as ClusterRecord[]
    },
    node: async () => lampsOf('x'),
  }
  const reads = nameReads(names.setNames, queue, load, () => true)
  reads.records()
  await tick()
  reads.forgetRecords()
  answer.open()
  await tick()
  await tick()
  assert.equal(names.get().channels, null)
  reads.records()
  await tick()
  await tick()
  assert.deepEqual(names.get().channels, [CH2])
})

test('after the editor goes away nothing more is read and nothing lands', async () => {
  const queue = nameQueue()
  const names = store()
  const log: string[] = []
  let live = true
  const answer = gate()
  const reads = nameReads(
    names.setNames,
    queue,
    loaders(async () => {
      await answer.wait
      return lampsOf('Стол')
    }, log),
    () => live,
  )
  reads.node('lamps', 1)
  reads.node('lamps', 2)
  reads.records()
  await tick()
  live = false
  answer.open()
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1'])
  assert.equal(names.get().lamps.size, 0)
  assert.equal(names.get().channels, null)
})

test('with a live socket the reconcile reads only what is unread; without one every named target', () => {
  const held: ClusterNames = { ...EMPTY, channels: [CH2], scenes: [CS0], lamps: new Map([[1, lampsOf('Стол')]]) }
  const want = { lamps: [1, 2], inputs: [3], records: true }
  assert.deepEqual(reconcileWant(held, want, true), { lamps: [2], inputs: [3], records: false })
  assert.deepEqual(reconcileWant(held, want, false), want)
})

test('a fresh gate lets one read through per interval', () => {
  let now = 1_000
  const fresh = freshGate(() => now, 10_000)
  assert.equal(fresh(), true)
  now += 9_999
  assert.equal(fresh(), false)
  now += 1
  assert.equal(fresh(), true)
})

test('a shared read that is still waiting is the answer to the next ask, not a second request', async () => {
  const queue = nameQueue()
  const held = gate()
  const log: string[] = []
  void queue.run(() => held.wait)
  let runs = 0
  const ask = () =>
    queue.shared('registry', async () => {
      runs += 1
      log.push('registry')
      return runs
    })
  const first = ask()
  const second = ask()
  assert.equal(first, second)
  held.open()
  assert.equal(await first, 1)
  assert.equal(await ask(), 2)
  assert.deepEqual(log, ['registry', 'registry'])
})

test('a stopped queue sends nothing more and says so to whoever waits', async () => {
  const queue = nameQueue()
  const held = gate()
  const log: string[] = []
  const first = queue.run(async () => {
    log.push('first')
    await held.wait
    return 'first'
  })
  const later = queue.shared('registry', async () => {
    log.push('registry')
    return 'registry'
  })
  queue.enqueue('lamps:1', async () => void log.push('lamps:1'))
  await tick()
  queue.stop()
  held.open()
  assert.equal(await first, 'first')
  await assert.rejects(later, new Error(QUEUE_STOPPED))
  await tick()
  assert.deepEqual(log, ['first'])
})

const lampsFrame = (node: number, infoSet: number) => ({
  type: 'ClusterLamps',
  payload: { nodes: [{ node, source: 'cached', lamps: 1, info_set: infoSet }] },
})
const inputsFrame = (node: number, set: number) => ({
  type: 'ClusterInputs',
  payload: { nodes: [{ node, source: 'cached', device_count: 1, set }] },
})
const infoFrame = (set: number) => ({
  type: 'ClusterInfo',
  payload: { nodes: [{ node: 1, source: 'cached', set, channels: 1, scenes: 1 }] },
})
const noFrames = (): Frames => ({ info: null, lamps: null, inputs: null })

function reading(log: string[]) {
  const names = store()
  const reads = nameReads(names.setNames, nameQueue(), loaders(async () => lampsOf('Стол'), log), () => true)
  return { names, reads }
}

test('the first frame after mount rereads a wanted node, and a later frame only when its set moved', async () => {
  const log: string[] = []
  const { reads } = reading(log)
  const frames = noFrames()
  const want = { lamps: [1], inputs: [1], records: true }
  takeFrame(lampsFrame(1, 4), want, frames, reads)
  takeFrame(inputsFrame(1, 7), want, frames, reads)
  takeFrame(infoFrame(2), want, frames, reads)
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1', 'inputs:1', 'channel', 'scene'])
  takeFrame(lampsFrame(1, 4), want, frames, reads)
  takeFrame(inputsFrame(1, 7), want, frames, reads)
  takeFrame(infoFrame(2), want, frames, reads)
  await tick()
  assert.equal(log.length, 4, 'an unchanged frame reads nothing')
  takeFrame(inputsFrame(1, 8), want, frames, reads)
  await tick()
  assert.deepEqual(log.slice(4), ['inputs:1'])
})

test('a frame about a node nobody names forgets what was read of it and reads nothing', async () => {
  const log: string[] = []
  const { names, reads } = reading(log)
  reads.node('lamps', 3)
  reads.records()
  await tick()
  await tick()
  assert.equal(names.get().lamps.has(3), true)
  log.length = 0
  const frames = noFrames()
  const want = { lamps: [], inputs: [], records: false }
  takeFrame(lampsFrame(3, 9), want, frames, reads)
  takeFrame(infoFrame(5), want, frames, reads)
  await tick()
  assert.deepEqual(log, [])
  assert.equal(names.get().lamps.has(3), false)
  assert.equal(names.get().channels, null)
})

test('a read forgotten while it still waits is not sent', async () => {
  const log: string[] = []
  const names = store()
  const answer = gate()
  const queue = nameQueue()
  const reads = nameReads(
    names.setNames,
    queue,
    loaders(async () => {
      await answer.wait
      return lampsOf('Стол')
    }, log),
    () => true,
  )
  reads.node('lamps', 1)
  reads.node('lamps', 3)
  await tick()
  reads.forget('lamps', [3])
  answer.open()
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1'])
  assert.equal(names.get().lamps.has(3), false)
  reads.node('lamps', 3)
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1', 'lamps:3'], 'a node wanted again is read')
})

test('a wanted node already being read is not asked a second time; a moved one is read again behind it', async () => {
  const log: string[] = []
  const names = store()
  const answer = gate()
  const reads = nameReads(
    names.setNames,
    nameQueue(),
    loaders(async () => {
      await answer.wait
      return lampsOf('Стол')
    }, log),
    () => true,
  )
  const want = { lamps: [1], inputs: [], records: false }
  reads.wanted(want)
  await tick()
  reads.wanted(want)
  reads.wanted(want)
  answer.open()
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1'])
  reads.node('lamps', 1)
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:1', 'lamps:1'])
})

test('a read that never answers gives the queue back after its deadline', async () => {
  const queue = nameQueue(5)
  const log: string[] = []
  const stuck = queue.run(() => new Promise<void>(() => undefined))
  const next = queue.run(async () => void log.push('next'))
  await assert.rejects(stuck, new RegExp(READ_TIMED_OUT))
  await next
  assert.deepEqual(log, ['next'])
})

test('the first reconcile after the socket was lost rereads every named target, whatever the interval', () => {
  let fresh = true
  const gate = reconcileGate(() => fresh)
  assert.deepEqual(gate.plan(true), { run: true, framesCarry: true })
  fresh = false
  assert.deepEqual(gate.plan(true), { run: false, framesCarry: true })
  gate.lost()
  assert.deepEqual(gate.plan(true), { run: true, framesCarry: false }, 'frames were missed while it was down')
  assert.deepEqual(gate.plan(true), { run: false, framesCarry: true }, 'once')
  assert.deepEqual(gate.plan(false), { run: false, framesCarry: false })
  fresh = true
  assert.deepEqual(gate.plan(false), { run: true, framesCarry: false })
  fresh = false
  assert.deepEqual(gate.plan(true), { run: true, framesCarry: false }, 'a poll without a socket also means frames were missed')
})

test('a document that names no cluster target wants nothing', () => {
  assert.equal(wantsNothing({ lamps: [], inputs: [], records: false }), true)
  assert.equal(wantsNothing({ lamps: [], inputs: [2], records: false }), false)
  assert.equal(wantsNothing({ lamps: [], inputs: [], records: true }), false)
})

test('an answer that comes after its deadline does not land over a newer read, and its node is read again', async () => {
  const names = store()
  const log: string[] = []
  const slow = gate()
  const answers = [async () => (await slow.wait, lampsOf('Старое')), async () => lampsOf('Новое'), async () => lampsOf('Третье')]
  const load = loaders(() => answers[log.filter((l) => l === 'lamps:3').length - 1](), log)
  const reads = nameReads(names.setNames, nameQueue(5), load, () => true, 5)
  reads.node('lamps', 3)
  await new Promise((r) => setTimeout(r, 20))
  assert.equal(names.get().lamps.has(3), false, 'the silent read left its node unread')
  reads.wanted({ lamps: [3], inputs: [], records: false })
  await tick()
  await tick()
  assert.deepEqual(log, ['lamps:3', 'lamps:3'], 'a node whose read timed out is not taken for one in flight')
  slow.open()
  await tick()
  await tick()
  const held = names.get().lamps.get(3) as unknown as { items: ClusterLamp[] }
  assert.equal(held.items[0].name, 'Новое')
})

const SLOW_DEADLINE_MS = 1000
const SLOW_REQUEST_MS = 600
const SLOW_PATIENCE_MS = 10_000

test('a read of two requests has the queue for two deadlines, and nothing starts before it ends', async () => {
  const names = store()
  const log: string[] = []
  const load: NameLoaders = {
    records: async (kind) => {
      log.push(kind)
      await new Promise((r) => setTimeout(r, SLOW_REQUEST_MS))
      return (kind === 'channel' ? [CH2] : [CS0]) as ClusterRecord[]
    },
    node: async (kind, n) => {
      log.push(`${kind}:${n}`)
      return lampsOf('Стол')
    },
  }
  const reads = nameReads(names.setNames, nameQueue(SLOW_DEADLINE_MS), load, () => true, SLOW_DEADLINE_MS)
  reads.records()
  reads.node('lamps', 1)
  const started = Date.now()
  while (!log.includes('lamps:1') && Date.now() - started < SLOW_PATIENCE_MS) await new Promise((r) => setTimeout(r, 10))
  await tick()
  assert.deepEqual(log, ['channel', 'scene', 'lamps:1'])
  assert.deepEqual(names.get().channels, [CH2])
})
