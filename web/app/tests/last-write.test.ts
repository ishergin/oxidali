import assert from 'node:assert/strict'
import test from 'node:test'

import type { Operation, OperationAccepted } from '../src/api/types.js'
import { sendLine } from '../src/last-sent.js'
import { lastWrites } from '../src/last-write.js'
import { runWithRetries } from '../src/op-retry.js'

const ACCEPTED: OperationAccepted = { operation_id: 'op', type: 'attribute_write', status: 'accepted' }
const PREEMPTED: Operation = { operation_id: 'op', type: 'attribute_write', status: 'failed', error: { code: 'preempted' } }
const SUCCEEDED: Operation = { operation_id: 'op', type: 'attribute_write', status: 'succeeded' }

function instance(ends: Operation[]) {
  const stamp = lastWrites()
  const line = sendLine<string>(() => undefined)
  const device: string[] = []
  const pauses: (() => void)[] = []
  const write = (setting: string) => (value: string) => {
    const end = ends.shift() ?? SUCCEEDED
    const answers = [end, SUCCEEDED]
    return runWithRetries(
      {
        start: async () => ACCEPTED,
        track: async () => {
          const op = answers.shift() ?? null
          if (op === SUCCEEDED) device.push(value)
          return op
        },
        startFailed: () => undefined,
        pause: () => new Promise<void>((resolve) => pauses.push(resolve)),
        wanted: stamp(setting),
      },
      3,
    )
  }
  const settle = () => new Promise<void>((resolve) => setImmediate(resolve))
  return { line, device, pauses, write, settle }
}

test('a write that stood down is not sent again over a later one that carries it', async () => {
  const { line, device, pauses, write, settle } = instance([PREEMPTED])
  const first = line.send('A', write('filter'))
  const second = line.send('AB', write('filter'))
  await settle()
  pauses.forEach((end) => end())
  await Promise.all([first, second])
  assert.deepEqual(device, ['AB'])
})

test('a later write of another setting does not take the repeat away', async () => {
  const { device, pauses, write, settle } = instance([PREEMPTED])
  const filter = write('filter')('A')
  const groups = write('groups')('3')
  await settle()
  pauses.forEach((end) => end())
  await Promise.all([filter, groups])
  assert.deepEqual(device, ['3', 'A'])
})
