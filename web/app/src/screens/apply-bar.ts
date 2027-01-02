export interface GearRow {
  virtual_lamp_id: number
  differs: boolean
}

export interface LampBinding {
  virtual_lamp_id: number
  binding?: object | null
}

export type BarState = { kind: 'edits' | 'retry'; count: number }

export function boundLamps(lamps: readonly LampBinding[]): Set<number> {
  return new Set(lamps.filter((lamp) => lamp.binding != null).map((lamp) => lamp.virtual_lamp_id))
}

export function applyBar(
  edits: number,
  rows: readonly GearRow[],
  bound: ReadonlySet<number>,
): BarState | null {
  if (edits > 0) return { kind: 'edits', count: edits }
  const differing = rows.filter((row) => row.differs && bound.has(row.virtual_lamp_id)).length
  return differing > 0 ? { kind: 'retry', count: differing } : null
}

export function barCount({ kind, count }: BarState): string {
  const what = kind === 'edits' ? 'pending edit' : 'row'
  return `${count} ${what}${count === 1 ? '' : 's'}`
}

export const differ = (count: number): string => (count === 1 ? 'differs' : 'differ')
