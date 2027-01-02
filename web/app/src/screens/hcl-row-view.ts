import type { HclSays, Room, RoomRow, RoomRowRead, RoomTarget } from '../api/types.js'
import { lightShare } from '../format.js'
import { rowKey } from './rooms-view.js'

export const LEAST_LEVEL = 1

const NOBODY_LEADS = 'no schedule leads its brightness'
const AT_NIGHT = ' At night the “Night” column gives the number, never the schedule.'

export const goesByHcl = (row: RoomRow) => row.usual_by_hcl && row.usual !== null

export const canGoByHcl = (row: RoomRowRead, held?: RoomRowRead) =>
  row.usual !== null && (row.usual_by_hcl || row.hcl_says.length > 0 || (held !== undefined && goesByHcl(held)))

const silent = (says: readonly HclSays[]) => says.filter(({ level }) => level === null)

function levelsNow(row: RoomRowRead): number[] {
  const own = row.usual ?? 0
  const said = row.hcl_says.map(({ level }) => level ?? own)
  return [...new Set(row.hcl_leads_all ? said : [...said, own])]
}

export interface ByHcl {
  number: string
  note: string | null
  trouble: string | null
}

export function byHclNow(row: RoomRowRead, burnsAt: number | null): ByHcl {
  if (row.hcl_says.length === 0) return { number: lightShare(row.usual ?? 0), note: null, trouble: NOBODY_LEADS }
  const levels = levelsNow(row)
  const mute = silent(row.hcl_says)
  const isElsewhere = burnsAt !== null && !levels.map(lightShare).includes(lightShare(burnsAt))
  const notes = [...mute.map(({ schedule_id }) => `“${schedule_id}” says nothing now`), ...(isElsewhere ? [`burns at ${lightShare(burnsAt)}`] : [])]
  return { number: `${levels.map(lightShare).join(' and ')} now`, note: notes.join(', ') || null, trouble: null }
}

export function whatTheySay({ hcl_says, hcl_leads_all, night }: RoomRowRead): string {
  const atNight = night === null ? '' : AT_NIGHT
  if (hcl_says.length === 0) return `Now ${NOBODY_LEADS}, so it comes on at this number.${atNight}`
  const each = hcl_says.map(({ schedule_id, level }) => `“${schedule_id}” says ${level === null ? 'nothing' : lightShare(level)} now`)
  const others = hcl_leads_all ? '' : ' No schedule leads the other lamps of the group: they come on at this number.'
  return `${each.join(', ')}.${others}${atNight}`
}

export function asHeard(room: Room, polled: Room | undefined): Room {
  const heard = new Map(polled?.rows.map((row) => [rowKey(row.target), row]))
  const withNews = (row: RoomRowRead): RoomRowRead => {
    const news = heard.get(rowKey(row.target))
    return news ? { ...row, hcl_says: news.hcl_says, hcl_leads_all: news.hcl_leads_all } : row
  }
  return { ...room, rows: room.rows.map(withNews) }
}

export const onlyColourHere = (schedule: string, rooms: readonly Room[]) => rooms.filter(({ only_colour_from }) => only_colour_from.includes(schedule))

export function levelOf(target: RoomTarget, levels: ReadonlyMap<number, number | null>, members: ReadonlyMap<number, readonly number[]>): number | null {
  if (target.scope === 'cluster_channel') return null
  const lamps = target.scope === 'group' ? (members.get(target.id) ?? []) : [target.id]
  const burning = new Set(lamps.map((lamp) => levels.get(lamp) ?? null).filter((level) => level !== null))
  return burning.size === 1 ? ([...burning][0] ?? null) : null
}
