import type { Room, RoomRow } from '../api/types.js'

const MOST_LIGHTS = 8
const MOST_NAMED = 3

export function leftOut({ rows }: Pick<Room, 'rows'>): RoomRow[] {
  const takesAll = rows.length <= MOST_LIGHTS || rows.every((row) => row.usual === null)
  const held = rows.filter((row) => takesAll || row.usual !== null).slice(0, MOST_LIGHTS)
  return rows.filter((row) => row.target.scope === 'cluster_channel' || !held.includes(row))
}

export function leftOutText(names: readonly string[]): string | null {
  if (names.length === 0) return null
  const said = names.length > MOST_NAMED ? `${names.length} lights` : names.join(', ')
  return `It holds ${MOST_LIGHTS} lights and reaches no cluster channel: ${said} ${names.length === 1 ? 'is' : 'are'} left out.`
}
