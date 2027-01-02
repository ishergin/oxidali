import assert from 'node:assert/strict'
import test from 'node:test'

import type { Operation, OperationAccepted } from '../src/api/types.js'
import { type FollowPorts, followOperation } from '../src/op-follow.js'

const ACCEPTED: OperationAccepted = { operation_id: 'op', type: 'group_apply', status: 'accepted' }
const RUNNING: Operation = { operation_id: 'op', type: 'group_apply', status: 'running' }
const SUCCEEDED: Operation = { operation_id: 'op', type: 'group_apply', status: 'succeeded' }
const HICCUP = new Error('Failed to fetch')
const REFUSED = new Error('401')
const DEADLINE = 5

type Answer = Operation | Error | null

function following(answers: Answer[], pushed: (reads: number) => Operation | null = () => null) {
  const seen = { reads: 0, updates: [] as string[], clock: 0 }
  const ports: FollowPorts = {
    read: async () => {
      const answer = answers[Math.min(seen.reads, answers.length - 1)] ?? null
      seen.reads += 1
      if (answer instanceof Error) throw answer
      return answer
    },
    pushed: () => pushed(seen.reads),
    pause: async () => {
      seen.clock += 1
    },
    now: () => seen.clock,
    isFinal: (error) => error === REFUSED,
    update: (op) => void seen.updates.push(op.status),
  }
  return { seen, run: () => followOperation(ACCEPTED, DEADLINE, ports) }
}

test('a read that fails on the way does not end the following of an operation', async () => {
  const { seen, run } = following([RUNNING, HICCUP, HICCUP, SUCCEEDED])
  assert.equal(await run(), SUCCEEDED)
  assert.equal(seen.reads, 4)
})

test('an outcome pushed while the reads fail is the outcome', async () => {
  const { run } = following([HICCUP], (reads) => (reads >= 2 ? SUCCEEDED : null))
  assert.equal(await run(), SUCCEEDED)
})

test('reads that fail to the deadline leave the outcome not known', async () => {
  const { seen, run } = following([HICCUP])
  await assert.rejects(run(), HICCUP)
  assert.equal(seen.clock, DEADLINE + 1)
})

test('a refused read is not repeated', async () => {
  const { seen, run } = following([REFUSED, SUCCEEDED])
  await assert.rejects(run(), REFUSED)
  assert.equal(seen.reads, 1)
})

test('a record not there yet is waited for, and one that went away is not known', async () => {
  assert.equal(await following([null, null, SUCCEEDED]).run(), SUCCEEDED)
  assert.equal((await following([RUNNING, null, SUCCEEDED]).run()).status, 'unknown')
  const never = following([null])
  assert.equal((await never.run()).status, 'unknown')
  assert.equal(never.seen.clock, DEADLINE + 1)
})

test('a pushed end is completed by one read, and stands when that read fails', async () => {
  const full = { ...SUCCEEDED, error: { code: 'x' } } as Operation
  const { seen, run } = following([full], () => SUCCEEDED)
  assert.equal(await run(), full)
  assert.deepEqual(seen.updates, ['succeeded'])
  assert.equal(await following([HICCUP], () => SUCCEEDED).run(), SUCCEEDED)
})

test('an operation still running at the deadline is told as it is', async () => {
  const { run } = following([RUNNING])
  assert.equal(await run(), RUNNING)
})
