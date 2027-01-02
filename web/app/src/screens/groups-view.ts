import type { ClusterNodePart, ClusterPartLink, ClusterRecord } from '../api/types.js'

export interface MembershipRow {
  desired: boolean[]
  applied: boolean[]
}

export function gearDiffers(row: MembershipRow): boolean {
  return row.desired.some((wanted, group) => wanted !== row.applied[group])
}

export const isPopoverLeft = (isNameTyped: boolean, isFocusInside: boolean): boolean => !isNameTyped && !isFocusInside

export interface GroupLock {
  channel: number
  name: string
  link: ClusterPartLink
  taken: boolean
}

export function groupLocks(
  adapter: number,
  parts: Pick<ClusterNodePart, 'adapter' | 'group' | 'record' | 'link' | 'taken'>[],
  records: Pick<ClusterRecord, 'number' | 'name'>[],
): Map<number, GroupLock> {
  const out = new Map<number, GroupLock>()
  for (const p of parts) {
    if (p.adapter !== adapter || p.group === undefined) continue
    const rec = p.link === 'live' ? records.find((r) => r.number === p.record.number) : undefined
    out.set(p.group, { channel: p.record.number, name: rec?.name ?? '', link: p.link, taken: p.taken })
  }
  return out
}

const LOCK_TAIL: Record<ClusterPartLink, string> = { live: '', orphan: ' · left over', unknown: ' · not heard' }

export function lockLabel(lock: GroupLock): string {
  if (lock.link !== 'live') return `CH${lock.channel}${LOCK_TAIL[lock.link]}`
  return lock.name ? `CH${lock.channel} · ${lock.name}` : `CH${lock.channel}`
}

export function lockHref(lock: GroupLock): string {
  return lock.link === 'live' ? `#/cluster/channels/${lock.channel}` : '#/cluster'
}

export const LOCKS_UNREAD =
  'The cluster’s channel parts could not be read, so a column whose group is in a cluster channel is not marked here.'

function lockVerb(g: number, lock: GroupLock, first: boolean): string {
  const verb = lock.taken ? 'was taken for' : 'is linked to'
  return first ? `G${g} ${verb} cluster channel ${lockLabel(lock)}` : `G${g} ${verb} ${lockLabel(lock)}`
}

export function lockHint(locks: Map<number, GroupLock>): string | null {
  const entries = [...locks.entries()].sort(([a], [b]) => a - b)
  if (entries.length === 0) return null
  const named = entries.map(([g, lock], i) => lockVerb(g, lock, i === 0))
  const list = named.length === 1 ? named[0] : `${named.slice(0, -1).join(', ')} and ${named[named.length - 1]}`
  return `${list}. A group in a channel, taken or linked, is the channel's: its column is closed here — no tick changes and no rename — and a click on its header opens the channel and the Home Assistant switch, not a name field. Its lamps are changed in the channel's row on Control → Cluster.`
}

export function lockNote(lock: GroupLock): string {
  if (lock.taken) return `Taken for cluster channel ${lockLabel(lock)}: its lamps are edited in the channel, not here.`
  return `Linked to cluster channel ${lockLabel(lock)} as it is: it keeps its name, and its lamps are edited in the channel, written into this group itself.`
}

export const GROUP_LINKED = 'cluster_group_linked'

export function linkedRefusal(e: unknown, group: number | null): { text: string; channel: number | null } | null {
  const err = e as { status?: unknown; message?: unknown; body?: { channel?: unknown; group_id?: unknown } } | null
  if (!err || err.status !== 409 || err.message !== GROUP_LINKED) return null
  const body = err.body
  const channel = typeof body?.channel === 'number' ? body.channel : null
  const g = typeof body?.group_id === 'number' ? body.group_id : group
  const where = channel === null ? 'a cluster channel' : `cluster channel CH${channel}`
  const which = g === null ? 'the group' : `G${g}`
  return { text: `Not saved: ${which} is in ${where}, so its lamps and name are changed in the channel, not here.`, channel }
}

export function dropLocked(edits: ReadonlyMap<string, boolean>, locks: Map<number, GroupLock>): ReadonlyMap<string, boolean> {
  const kept = [...edits.entries()].filter(([key]) => !locks.has(Number(key.split(':')[1])))
  return kept.length === edits.size ? edits : new Map(kept)
}

export const cellKey = (lamp: number, group: number) => `${lamp}:${group}`

export function cellsToSave(
  edits: ReadonlyMap<string, boolean>,
  rows: readonly { virtual_lamp_id: number; desired: boolean[] }[],
  locks: Map<number, GroupLock>,
): ReadonlyMap<string, boolean> {
  const held = new Map(rows.flatMap((row) => row.desired.map((isIn, group) => [cellKey(row.virtual_lamp_id, group), isIn] as const)))
  return new Map([...dropLocked(edits, locks)].filter(([key, wanted]) => held.get(key) !== wanted))
}
