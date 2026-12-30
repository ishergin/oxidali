import type { KeyRow, RoomKey } from '../api/types.js'
import { type Gesture, type KeyNames, ROOM_TEXT, gestureOf, hasWork, keyTitle, rulesText, workSentence, workText } from './key-view.js'
import type { KeysOfADevice } from './set-on-keys.js'

const FEW_KEYS = 2

export interface KeyInRoom {
  instance: number
  title: string
  lines: { gesture: Gesture; does: string }[]
}

export interface DeviceInRoom {
  short: number
  name: string
  keys: KeyInRoom[]
  others: string[]
}

export const calledBy = (short: number, name: string | null | undefined) => name || `SA ${String(short).padStart(2, '0')}`

export const lowerFirst = (text: string) => text.charAt(0).toLowerCase() + text.slice(1)
export const busy = (row: KeyRow) => hasWork(row) || row.rules.length > 0
const unique = <T>(values: readonly T[]) => [...new Set(values)]

function keysOn(device: KeysOfADevice | undefined, keys: readonly RoomKey[]): KeyInRoom[] {
  const order = device?.cells.map(({ instance }) => instance) ?? []
  const placed = unique(keys.map(({ instance }) => instance)).sort((a, b) => order.indexOf(a) - order.indexOf(b) || a - b)
  return placed.map((instance) => ({
    instance,
    title: device?.cells.find((cell) => cell.instance === instance)?.title ?? keyTitle(instance, undefined),
    lines: keys.filter((key) => key.instance === instance).map((key) => ({ gesture: gestureOf(key.gesture), does: ROOM_TEXT[key.verb] })),
  }))
}

function othersOn(device: KeysOfADevice | undefined, here: readonly KeyInRoom[]): string[] {
  const free = device?.cells.filter(({ instance }) => !here.some((key) => key.instance === instance)) ?? []
  return free.filter(({ instance }) => device?.rows.some((row) => row.instance === instance && busy(row))).map(({ title }) => title)
}

export function devicesInRoom(keys: readonly RoomKey[], devices: readonly KeysOfADevice[], nameOf: (short: number) => string | null | undefined): DeviceInRoom[] {
  return unique(keys.map((key) => key.short_address)).map((short) => {
    const device = devices.find((one) => one.short === short)
    const held = keysOn(device, keys.filter((key) => key.short_address === short))
    return { short, name: calledBy(short, device?.name ?? nameOf(short)), keys: held, others: othersOn(device, held) }
  })
}

export const listText = (titles: readonly string[]) =>
  titles.length < 2 ? titles.join() : `${titles.slice(0, -1).join(', ')} and ${titles[titles.length - 1]}`

export function silentKeys(devices: readonly DeviceInRoom[]): { title: string; text: string } | null {
  const count = devices.reduce((sum, { keys }) => sum + keys.length, 0)
  if (count === 0) return null
  const text = devices.map(({ name, keys }) => `${name}, ${listText(keys.map(({ title }) => title))}`).join('; ')
  return { title: `${count} ${count === 1 ? 'key' : 'keys'} will do nothing`, text }
}

export interface DeviceLink {
  short: number
  name: string
  text: string
}

export const linksInRoom = (devices: readonly DeviceInRoom[]): DeviceLink[] =>
  devices.map(({ short, name, keys }) => ({ short, name, text: keys.map(({ title }) => title).join(', ') }))

function doesOnKey(rows: readonly KeyRow[], names: KeyNames): string {
  const [first, ...more] = rows
  if (more.length > 0) return 'other actions'
  return hasWork(first) ? lowerFirst(workText(first, names)) : `${first.rules.length === 1 ? 'rule' : 'rules'} ${rulesText(first.rules)}`
}

export function linksInNoRoom(devices: readonly KeysOfADevice[], names: KeyNames): DeviceLink[] {
  return devices.flatMap((device) => {
    const free = device.cells.flatMap(({ instance, title }) => {
      const rows = device.rows.filter((row) => row.instance === instance && busy(row))
      return rows.length > 0 && rows.every((row) => row.room === null) ? [{ title, rows }] : []
    })
    const link = (text: string) => ({ short: device.short, name: calledBy(device.short, device.name), text })
    if (free.length <= FEW_KEYS) return free.map(({ title, rows }) => link(`${title}, ${doesOnKey(rows, names)}`))
    return [link(`${free.map(({ title }) => title).join(', ')}, other actions`)]
  })
}

export function takenText(row: Pick<KeyRow, 'action' | 'room' | 'rules'> | undefined, room: number, names: KeyNames): string | null {
  if (!row || !hasWork(row)) return null
  return row.room?.room_id === room ? null : workSentence(row, names)
}
