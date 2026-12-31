import type { NightBegins, Room, RoomBody, RoomList, RoomRow, RoomRowRead, RoomTarget } from '../api/types.js'
import { companyToSend, linkOfField, sourceName } from './company-view.js'
import { type KeyNames, targetName } from './key-view.js'
import { asked } from './sensors-view.js'

export type Column = 'usual' | 'night'

export const COLUMNS: readonly (readonly [Column, string])[] = [
  ['usual', 'Usual'],
  ['night', 'Night'],
]

export const START_LEVEL: Readonly<Record<Column, number>> = { usual: 200, night: 86 }

export const NAME_MOST_BYTES = 64

const LEVELS_PER_DECADE = 253 / 3
const FULL_LEVEL = 254
const FULL_SHARE = 100
const WHOLE_PERCENT_FROM = 9.95
const PAUSE_MOST_MS = 60_000
const PAUSE_STEP_MS = 100
const MS_PER_SECOND = 1000

export function lightShare(level: number): string {
  const share = FULL_SHARE * 10 ** ((level - FULL_LEVEL) / LEVELS_PER_DECADE)
  return `${share < WHOLE_PERCENT_FROM ? Number(share.toFixed(1)) : Math.round(share)} %`
}

export const pauseText = (ms: number | null) => (ms === null ? '' : String(ms / MS_PER_SECOND))

export function pauseOf(typed: string): number | null | undefined {
  const text = typed.trim().replace(',', '.')
  if (text === '') return null
  const steps = Math.round((Number(text) * MS_PER_SECOND) / PAUSE_STEP_MS)
  const ms = steps * PAUSE_STEP_MS
  return ms >= 0 && ms <= PAUSE_MOST_MS ? ms : undefined
}

export const rowKey = (target: RoomTarget) => JSON.stringify([target.scope, 'adapter_id' in target ? target.adapter_id : null, target.id])

export const sameLight = (a: RoomTarget, b: RoomTarget) => rowKey(a) === rowKey(b)

export const badgeOf = (target: RoomTarget) =>
  target.scope === 'virtual_lamp' ? null : `${target.scope === 'group' ? 'group' : 'channel'} ${target.id}`

function nightBody(night: NightBegins): NightBegins {
  if (night.begins === 'with_the_house') return night
  const takes_along = [...night.takes_along].sort((a, b) => a - b)
  if (night.key === null) return { ...night, takes_along }
  const { missing: _, ...key } = night.key
  return { ...night, takes_along, key }
}

export function bodyOf(room: RoomBody, revision: number): RoomBody {
  return {
    revision,
    name: room.name.trim(),
    off_order: room.off_order,
    pause_ms: room.pause_ms,
    night: nightBody(room.night),
    sensors: room.sensors.map(asked),
    ...(room.sensors.length > 0 && { by_sensor: room.by_sensor }),
    rows: room.rows.map(({ target, usual, usual_by_hcl, night, pause_ms, nightlight, comes_on_with }) => ({
      target,
      usual,
      usual_by_hcl: usual_by_hcl && usual !== null,
      night,
      pause_ms,
      nightlight,
      comes_on_with: companyToSend(comes_on_with),
    })),
  }
}

export interface RoomEdit {
  base: Room
  room: Room
}

export type Edits = ReadonlyMap<number, RoomEdit>

export const NO_EDITS: Edits = new Map()

const sameRoom = (a: Room, b: Room) => JSON.stringify(bodyOf(a, 0)) === JSON.stringify(bodyOf(b, 0))

export function withEdit(edits: Edits, held: Room, room: Room): Edits {
  const base = edits.get(held.id)?.base ?? held
  const next = new Map(edits)
  if (base.name === room.name && sameRoom(base, room)) next.delete(held.id)
  else next.set(held.id, { base, room })
  return next
}

export function without(edits: Edits, id: number): Edits {
  const next = new Map(edits)
  next.delete(id)
  return next
}

export function stillToSave(edits: Edits, rooms: readonly Room[]): Edits {
  const saved = rooms.filter((room) => {
    const edit = edits.get(room.id)
    return edit !== undefined && room.revision !== edit.base.revision && sameRoom(room, edit.room)
  })
  return saved.length === 0 ? edits : saved.reduce((left, { id }) => without(left, id), edits)
}

export interface Saved {
  rooms: Room[]
  refused: { room: Room; why: unknown }[]
}

export async function saveEach(edits: Edits, send: (id: number, body: RoomBody) => Promise<Room>, stopped: () => boolean): Promise<Saved> {
  const done: Saved = { rooms: [], refused: [] }
  for (const [id, { base, room }] of edits) {
    if (stopped()) break
    try {
      done.rooms.push(await send(id, bodyOf(room, base.revision)))
    } catch (why) {
      done.refused.push({ room, why })
    }
  }
  return done
}

export const withRooms = (list: RoomList, saved: readonly Room[]): RoomList => ({
  ...list,
  rooms: list.rooms.map((one) => saved.find(({ id }) => id === one.id) ?? one),
})

export const changesLights = (held: Room, now: Room) =>
  held.rows.length !== now.rows.length || now.rows.some(({ target }) => !held.rows.some((row) => sameLight(row.target, target)))

const asNew = (row: RoomRow): RoomRowRead => ({ ...row, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false })

export const withRow = (room: Room, row: RoomRow): Room => ({ ...room, rows: [...room.rows, asNew(row)] })

export const withoutRow = (room: Room, target: RoomTarget): Room => ({ ...room, rows: room.rows.filter((row) => !sameLight(row.target, target)) })

export function withChange(room: Room, target: RoomTarget, change: Partial<RoomRow>): Room {
  return { ...room, rows: room.rows.map((row) => (sameLight(row.target, target) ? { ...row, ...change } : row)) }
}

export function moved(room: Room, index: number, by: -1 | 1): Room {
  const rows = [...room.rows]
  const [row] = rows.splice(index, 1)
  rows.splice(index + by, 0, row)
  return { ...room, rows }
}

export type NameProblem = 'empty' | 'long' | 'taken'

export const NAME_PROBLEMS: Readonly<Record<NameProblem, string>> = {
  empty: 'a room needs a name',
  long: `the name is longer than ${NAME_MOST_BYTES} bytes`,
  taken: 'there is a room with this name',
}

export function nameProblem(name: string, rooms: readonly { id: number; name: string }[], own: number | null): NameProblem | null {
  const typed = name.trim()
  if (typed === '') return 'empty'
  if (new TextEncoder().encode(typed).length > NAME_MOST_BYTES) return 'long'
  if (rooms.some((room) => room.id === own && room.name === typed)) return null
  return rooms.some((room) => room.id !== own && room.name.toLowerCase() === typed.toLowerCase()) ? 'taken' : null
}

export function standsIn(rooms: readonly Room[]): ReadonlyMap<string, Room> {
  return new Map(rooms.flatMap((room) => room.rows.map((row) => [rowKey(row.target), room] as const)))
}

export const roomName = (rooms: readonly Room[], id: number) => rooms.find((room) => room.id === id)?.name ?? `room ${id}`

export function rowNotes(row: RoomRowRead, rooms: readonly Room[], names: KeyNames): string[] {
  if (row.missing) return ['no such lamp']
  return row.elsewhere.map(
    ({ adapter_id, id, room_id }) =>
      `${targetName({ scope: 'virtual_lamp', adapter_id, id }, names)} is in this group and stands in ${roomName(rooms, room_id)}: the row there counts`,
  )
}

export const nothingAtNight = (room: Room) => room.rows.length > 0 && room.rows.every((row) => row.night === null)

export const DIAGNOSTICS: Readonly<Record<NonNullable<RoomList['diagnostic']>, readonly [string, string]>> = {
  unreadable: ['The stored rooms and master switches cannot be read', 'What was read before stays in force. The controller tries again every second and takes no changes until then.'],
  damaged: ['The stored rooms and master switches were damaged', 'The controller has none now. The next one saved here takes their place.'],
  newer_version: ['The stored rooms and master switches were written by a newer firmware', 'This one cannot read them and has none. The next one saved here takes their place.'],
}

interface Told {
  message?: string
  field?: string
  lamp?: { adapter_id: number; id: number }
  room_id?: number
  limit?: number
}

const HOURS_OF_THE_NIGHT = /(^|\.)(not_before|at_latest|until_weekday|until_weekend)$/
const ROW_OF_FIELD = /^rows\[(\d+)\]/

export function refusal(body: unknown, room: Room | null, rooms: readonly Room[], names: KeyNames): string | null {
  const told = (body ?? {}) as Told
  const other = told.room_id === undefined ? '' : roomName(rooms, told.room_id)
  const row = room?.rows[Number(told.field?.match(ROW_OF_FIELD)?.[1] ?? -1)]
  const light = row ? targetName(row.target, names) : 'a light'
  const link = linkOfField(told.field, row)
  const source = link ? sourceName(link.source, names) : 'a light'
  if (HOURS_OF_THE_NIGHT.test(told.message ?? '')) return 'the hours of the night do not follow one another: “not before”, “at the latest”, then both “until”.'
  switch (told.message) {
    case 'room_stale_revision':
      return 'it was changed on another screen meanwhile.'
    case 'night_stale_revision':
      return 'they were changed on another screen meanwhile.'
    case 'room_cannot_take_along':
      if (!rooms.some(({ id }) => id === told.room_id)) return `${other} is not there any more. Take it out of “Takes along”.`
      return `${other} begins the night by itself, so no room takes it along.`
    case 'room_is_taken_along':
      return `${other} takes this room along, so its night does not begin by itself.`
    case 'room_name_taken':
      return 'there is a room with this name.'
    case 'room_lamp_taken': {
      const lamp = told.lamp ? targetName({ scope: 'virtual_lamp', ...told.lamp }, names) : 'a lamp'
      const held = row?.target.scope === 'virtual_lamp' ? light : `${light} holds the lamp ${lamp}, and it`
      return `${held} stands in ${other}. A lamp stands in one room.`
    }
    case 'room_light_taken':
      return `${light} stands in ${other}. A light stands in one room.`
    case 'room_light_unknown':
      return `the controller has no ${light}.`
    case 'room_rows_limit_reached':
      return `${told.limit} lights in all rooms together is all the controller keeps.`
    case 'room_sensors_limit_reached':
      return `${told.limit} MQTT sensors in all rooms together is all the controller keeps.`
    case 'room_sensor_unknown':
      return 'the controller knows no such sensor. Find it again on the page Input devices.'
    case 'room_sensor_topic_is_ours':
      return 'the controller itself speaks on this topic, so it is no sensor.'
    case 'home_place_unknown':
      return 'the controller does not know where home is, so it cannot tell the sunset. Give the place to an HCL schedule, or choose something else than “after sunset”.'
    case 'room_source_unknown':
      return `there is no ${source} any more, so ${light} cannot come on with it.`
    case 'room_source_cannot_lead':
      return `${light} cannot come on with ${source}: it is the same light, or it comes on with others itself, or it has no lamp of its own.`
    case 'room_light_leads_another':
      return `a light in ${other} comes on with ${light}, so ${light} cannot come on with anything else.`
    case 'room_links_limit_reached':
      return `${told.limit} rooms and lights to come on with, counted in all rooms together, is all the controller keeps.`
    case 'rooms_limit_reached':
      return `${told.limit} rooms is all the controller keeps. Delete one, or put the lights into a room there is.`
    default:
      return null
  }
}

const REFUSED_BY_STATUS: Readonly<Record<string, string>> = {
  store_failed: 'the controller could not write it to flash. The table it had before is in force.',
  confirmation_timeout: 'the controller did not answer in time; it may have done it all the same.',
  not_found: 'it was deleted on another screen.',
  execution_failed: 'a part of it was lost on the way and nothing was written. Save again.',
}

export const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)

export const refusedBy = (code: string) => REFUSED_BY_STATUS[code] ?? null
