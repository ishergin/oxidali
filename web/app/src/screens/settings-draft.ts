import { fieldPatch, withFieldEdit } from './field-edits.js'
import { withGroupToggled } from './poller-groups.js'

export interface SettingsSelection<T> {
  key: keyof T
  order: readonly string[]
}

export interface FieldDraft<T> {
  base: T
  edits: Partial<T>
}

function mergeSelection(base: string[], wanted: string[], current: string[], order: readonly string[]) {
  let merged = current.filter((item) => !base.includes(item) || wanted.includes(item))
  for (const item of order) {
    if (wanted.includes(item) && !base.includes(item) && !merged.includes(item)) {
      merged = withGroupToggled(merged, item, order)
    }
  }
  return merged
}

export function pendingFields<T extends object>(
  { base, edits }: FieldDraft<T>,
  latest: T,
  selection?: SettingsSelection<T>,
): Partial<T> {
  if (!selection) return fieldPatch(edits, latest)
  const { key, order } = selection
  const before = base[key]
  const wanted = edits[key]
  const current = latest[key]
  if (!Array.isArray(before) || !Array.isArray(wanted) || !Array.isArray(current)) {
    return fieldPatch(edits, latest)
  }
  const merged = mergeSelection(before, wanted, current, order)
  return fieldPatch<T>({ ...edits, [key]: merged }, latest)
}

export function editDraft<T extends object>(
  draft: FieldDraft<T> | null,
  latest: T,
  change: Partial<T>,
  selection?: SettingsSelection<T>,
): FieldDraft<T> | null {
  const pending = draft ? pendingFields(draft, latest, selection) : {}
  const edits = withFieldEdit(pending, change, latest)
  return edits && { base: latest, edits }
}

export async function applyDraft<T extends object>(
  draft: FieldDraft<T>,
  read: () => Promise<T>,
  send: (patch: Partial<T>) => Promise<T>,
  selection?: SettingsSelection<T>,
): Promise<T> {
  const latest = await read()
  const patch = pendingFields(draft, latest, selection)
  const items = selection && patch[selection.key]
  if (Array.isArray(items) && !items.length) {
    throw new Error('The selection changed on the controller. Choose at least one item and try again.')
  }
  return Object.keys(patch).length ? send(patch) : latest
}
