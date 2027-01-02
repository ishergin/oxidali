const MOST_GROUP = 31
const NO_GROUP = ['', '—']

export type GroupSlots = readonly (number | null)[]

export function withEventToggled(filter: readonly number[], bit: number): number[] {
  const [low = 0, ...rest] = filter
  return [low ^ (1 << bit), ...rest]
}

export function typedGroup(raw: string): number | null | undefined {
  const text = raw.trim()
  if (NO_GROUP.includes(text)) return null
  const group = Number(text)
  return Number.isInteger(group) && group >= 0 && group <= MOST_GROUP ? group : undefined
}

export const withGroupIn = (groups: GroupSlots, slot: number, group: number | null): GroupSlots =>
  groups.map((held, at) => (at === slot ? group : held))
