import type { Operation, OperationAccepted } from './api/types.js'
import { isOver } from './format.js'

export interface FollowPorts {
  read: () => Promise<Operation | null>
  pushed: () => Operation | null
  pause: () => Promise<void>
  now: () => number
  isFinal: (error: unknown) => boolean
  update?: (op: Operation) => void
}

async function fullRecord(ports: FollowPorts, ended: Operation): Promise<Operation> {
  const full = await ports.read().catch(() => null)
  if (full) ports.update?.(full)
  return full ?? ended
}

async function readUntil(ports: FollowPorts, deadline: number): Promise<Operation | null | undefined> {
  try {
    return await ports.read()
  } catch (error) {
    if (ports.isFinal(error) || ports.now() > deadline) throw error
    return undefined
  }
}

const lost = ({ operation_id, type }: OperationAccepted): Operation => ({ operation_id, type, status: 'unknown' })

export async function followOperation(accepted: OperationAccepted, deadline: number, ports: FollowPorts): Promise<Operation> {
  let wasRead = false
  for (;;) {
    const ended = ports.pushed()
    if (ended && isOver(ended)) return fullRecord(ports, ended)
    await ports.pause()
    const op = await readUntil(ports, deadline)
    if (op === undefined) continue
    const isLate = ports.now() > deadline
    if (op === null) {
      if (wasRead || isLate) return lost(accepted)
      continue
    }
    wasRead = true
    ports.update?.(op)
    if (isOver(op) || isLate) return op
  }
}
