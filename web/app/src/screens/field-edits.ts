const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null

export function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (!isObject(a) || !isObject(b) || Array.isArray(a) !== Array.isArray(b)) return false
  return [...new Set([...Object.keys(a), ...Object.keys(b)])].every((key) => sameValue(a[key], b[key]))
}

export function fieldsOnScreen<T extends object>(edits: Partial<T>, latest: T): T {
  return { ...latest, ...edits }
}

export function fieldPatch<T extends object>(edits: Partial<T>, latest: Partial<T>): Partial<T> {
  const patch: Partial<T> = {}
  for (const key of Object.keys(edits) as (keyof T)[]) {
    if (!sameValue(edits[key], latest[key])) patch[key] = edits[key]
  }
  return patch
}

export function withFieldEdit<T extends object>(
  edits: Partial<T>,
  change: Partial<T>,
  latest: T,
): Partial<T> | null {
  const kept = fieldPatch({ ...edits, ...change }, latest)
  return Object.keys(kept).length > 0 ? kept : null
}

export function withoutSent<T extends object>(edits: Partial<T>, sent: Partial<T>): Partial<T> | null {
  const kept = fieldPatch(edits, sent)
  return Object.keys(kept).length > 0 ? kept : null
}

export async function sendFieldsOnFreshRead<T extends object>(
  edits: Partial<T>,
  read: () => Promise<T>,
  send: (patch: Partial<T>) => Promise<unknown>,
): Promise<Partial<T>> {
  const patch = fieldPatch(edits, await read())
  if (Object.keys(patch).length > 0) await send(patch)
  return patch
}

export function unsavedLineOf<T extends object>(labels: readonly (readonly [keyof T, string])[], patch: Partial<T>): string {
  const names = labels.filter(([key]) => key in patch).map(([, label]) => label)
  if (names.length === 0) return 'No unsaved changes'
  const noun = names.length === 1 ? 'unsaved change' : 'unsaved changes'
  return `${names.length} ${noun} · ${names.join(', ')}`
}
