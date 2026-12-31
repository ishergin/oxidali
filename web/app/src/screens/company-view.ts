import type { ComesOnWith, KeyTarget, LightSource, LinkTime, Room, RoomLink, RoomRow, RoomRowRead, RoomTarget } from '../api/types.js'
import { type KeyNames, roomCalled, targetName } from './key-view.js'

interface Choices<T> {
  label: string
  options: { value: T; label: string }[]
}

export const ON_ITS_OWN: ComesOnWith = { own: true, others: [] }

export const MOST_OTHERS = 4

export const LINE_WIDTH = 6

export const WHEN: readonly (readonly [LinkTime, string])[] = [
  ['always', 'at any time'],
  ['after_sunset', 'after sunset'],
  ['at_night', 'at night'],
]

const NOT_THERE = 'is not there any more, so nothing comes on with it'
const CANNOT_LEAD = 'comes on with others itself or has no lamp of its own, so nothing comes on with it'

export const sourceKey = (source: LightSource) => JSON.stringify([source.scope, 'adapter_id' in source ? source.adapter_id : null, source.id])

export const sourceName = (source: LightSource, names: KeyNames) => (source.scope === 'room' ? roomCalled(source.id, names) : targetName(source, names))

const KINDS: Readonly<Record<LightSource['scope'], string>> = { room: 'room', virtual_lamp: 'lamp', group: 'group', cluster_channel: 'channel' }

export const sourceKind = ({ scope }: LightSource) => KINDS[scope]

export const companyToSend = ({ own, others }: ComesOnWith): ComesOnWith => ({ own, others: others.map(({ source, when }) => ({ source, when })) })

export const troubleOf = ({ trouble }: RoomLink) => (trouble === 'missing' ? NOT_THERE : trouble === 'cannot_lead' ? CANNOT_LEAD : null)

const inShort = ({ trouble }: RoomLink) => (trouble === 'missing' ? ' (gone)' : trouble === 'cannot_lead' ? ' (not in force)' : '')

function linkText(link: RoomLink, names: KeyNames): string {
  const time = { always: '', at_night: ' at night', after_sunset: ' after sunset' }[link.when]
  return `${sourceName(link.source, names)}${time}${inShort(link)}`
}

export function companyText({ own, others }: ComesOnWith, names: KeyNames): string {
  const led = others.map((link) => linkText(link, names)).join(', ')
  if (own) return led === '' ? 'with this room' : `with this room and ${led}`
  return led === '' ? 'by itself only' : `with ${led}`
}

export function howItsRoomLeads({ comes_on_with: { own }, nightlight }: RoomRow): string {
  if (own) return 'its keys and sensors switch this light'
  return nightlight ? 'its keys, its sensors and “Good night” leave this light alone' : 'its keys and sensors leave this light alone; “Good night” puts it out'
}

export const isOrdinary = ({ own, others }: ComesOnWith) => own && others.length === 0

export function countsForItsRoom({ comes_on_with: { own, others } }: RoomRow, rooms: readonly Room[], isLit: (target: KeyTarget) => boolean | null): boolean {
  const leadsAndIsLit = (one: RoomRow) => one.comes_on_with.others.length === 0 && isLit(one.target) === true
  const isLitSource = ({ source }: RoomLink) =>
    source.scope === 'room' ? rooms.some(({ id, rows }) => id === source.id && rows.some(leadsAndIsLit)) : isLit(source) === true
  return own && !others.some(isLitSource)
}

export interface LedHere {
  room: Room
  target: RoomTarget
  when: LinkTime
}

export function ledFrom(id: number, rooms: readonly Room[]): LedHere[] {
  return rooms.flatMap((room) =>
    room.rows.flatMap(({ target, comes_on_with: { others } }) =>
      others.filter(({ source }) => source.scope === 'room' && source.id === id).map(({ when }) => ({ room, target, when })),
    ),
  )
}

export function whatCanLead(room: Room, row: RoomRow, rooms: readonly Room[], lights: readonly Choices<RoomTarget>[]): Choices<LightSource>[] {
  const led = rooms.flatMap(({ rows }) => rows.filter((one) => one.comes_on_with.others.length > 0))
  const out = new Set([...led.map(({ target }) => target), row.target, ...row.comes_on_with.others.map(({ source }) => source)].map(sourceKey))
  const others = rooms.filter(({ id }) => id !== room.id).map(({ id, name }) => ({ value: { scope: 'room' as const, id }, label: name }))
  const groups: Choices<LightSource>[] = [{ label: 'Rooms', options: others }, ...lights]
  return groups.map(({ label, options }) => ({ label, options: options.filter(({ value }) => !out.has(sourceKey(value))) })).filter(({ options }) => options.length > 0)
}

const withOthers = (row: RoomRow, others: RoomLink[]): ComesOnWith => ({ ...row.comes_on_with, others })

export const withLink = (row: RoomRow, source: LightSource) => withOthers(row, [...row.comes_on_with.others, { source, when: 'always' }])

export const withoutLink = (row: RoomRow, source: LightSource) => withOthers(row, row.comes_on_with.others.filter((link) => sourceKey(link.source) !== sourceKey(source)))

export const withTime = (row: RoomRow, source: LightSource, when: LinkTime) =>
  withOthers(row, row.comes_on_with.others.map((link) => (sourceKey(link.source) === sourceKey(source) ? { ...link, when } : link)))

export function neverComesOn(row: RoomRow): string | null {
  if (row.comes_on_with.others.length === 0) return null
  if (row.usual === null && row.night === null) return 'It stays off in both columns of the table, so nothing lights it.'
  if (row.night === null && row.comes_on_with.others.some(({ when }) => when === 'at_night')) return 'It stays off at night in the table, so nothing lights it then.'
  return null
}

export function linkOfField(field: string | undefined, row: RoomRowRead | undefined): RoomLink | undefined {
  return row?.comes_on_with.others[Number(field?.match(/comes_on_with\.others\[(\d+)\]/)?.[1] ?? -1)]
}
