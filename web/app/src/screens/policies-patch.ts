import type { Policies, PolicyException } from '../api/types.js'
import { fieldPatch } from './field-edits.js'

export type PolicyFields = Omit<Policies, 'manages_anything'>
type PolicyLevels = Omit<PolicyFields, 'exceptions'>

interface ExceptionEdits {
  added: PolicyException[]
  removed: PolicyException[]
}

export type PolicyEdits = Partial<PolicyLevels> & { exceptions?: ExceptionEdits }

export const exceptionKey = (e: PolicyException) => `${e.adapter_id}:${e.short_address}`

const sameExceptions = (a: PolicyException[], b: PolicyException[]) =>
  a.map(exceptionKey).join() === b.map(exceptionKey).join()

export function sortedExceptions(list: PolicyException[]): PolicyException[] {
  return [...list].sort((x, y) => x.adapter_id - y.adapter_id || x.short_address - y.short_address)
}

const keysOf = (list: PolicyException[]) => new Set(list.map(exceptionKey))

const without = (list: PolicyException[], gone: Set<string>) =>
  list.filter((e) => !gone.has(exceptionKey(e)))

function exceptionsWith(latest: PolicyException[], edits?: ExceptionEdits) {
  if (!edits) return latest
  const kept = without(latest, keysOf(edits.removed))
  return sortedExceptions([...kept, ...without(edits.added, keysOf(kept))])
}

export function policyOnScreen<T extends PolicyFields>(edits: PolicyEdits, latest: T): T {
  const { exceptions, ...levels } = edits
  return { ...latest, ...levels, exceptions: exceptionsWith(latest.exceptions, exceptions) }
}

export function policyPatch(edits: PolicyEdits, latest: PolicyFields): Partial<PolicyFields> {
  const { exceptions, ...levels } = edits
  const patch = fieldPatch<PolicyFields>(levels, latest)
  if (exceptions) {
    const list = exceptionsWith(latest.exceptions, exceptions)
    if (!sameExceptions(list, sortedExceptions(latest.exceptions))) patch.exceptions = list
  }
  return patch
}

export function withEdit(
  edits: PolicyEdits,
  change: Partial<PolicyFields>,
  latest: PolicyFields,
): PolicyEdits | null {
  const { exceptions: wanted, ...levels } = change
  const { exceptions: prior, ...previous } = edits
  const kept: PolicyEdits = fieldPatch<PolicyLevels>({ ...previous, ...levels }, latest)
  const stored = latest.exceptions
  const list = wanted ?? exceptionsWith(stored, prior)
  const added = without(list, keysOf(stored))
  const removed = without(stored, keysOf(list))
  if (added.length || removed.length) kept.exceptions = { added, removed }
  return Object.keys(kept).length > 0 ? kept : null
}

export async function sendOnFreshRead<T extends PolicyFields, R>(
  edits: PolicyEdits,
  read: () => Promise<T>,
  send: (patch: Partial<PolicyFields>) => Promise<R>,
): Promise<T | R> {
  const latest = await read()
  const patch = policyPatch(edits, latest)
  return Object.keys(patch).length ? send(patch) : latest
}
