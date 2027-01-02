import type { KeyRow, KeySaveBody, MasterSwitch, Room, RoomKey, RoomVerb } from '../api/types.js'
import { notYetText } from '../components/loaded-view.js'
import { dimsTheRoom } from './key-dims.js'
import { HOLD, type RoomChoice, WAYS, type Way, roomChoice, turnsTheNight, wayOf } from './key-form.js'
import { type Gesture, type KeyNames, ROOM_TEXT, deedTargets, deedText, gestureOf, hasWork, keyTitle, masterText, rulesText, workSentence, workText } from './key-view.js'
import { comesOnBy, stepsOf } from './masters-view.js'
import type { KeysOfADevice } from './set-on-keys.js'

const FEW_KEYS = 2

export interface KeyInRoom {
  instance: number
  title: string
  lines: { gesture: Gesture; does: string }[]
  doesMore: boolean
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

type Says = (verb: RoomVerb) => string

const roomText: Says = (verb) => ROOM_TEXT[verb]

function keysOn(device: KeysOfADevice | undefined, keys: readonly RoomKey[], says: Says): KeyInRoom[] {
  const order = device?.cells.map(({ instance }) => instance) ?? []
  const placed = unique(keys.map(({ instance }) => instance)).sort((a, b) => order.indexOf(a) - order.indexOf(b) || a - b)
  return placed.map((instance) => {
    const here = keys.filter((key) => key.instance === instance)
    const isHere = (row: KeyRow) => here.some((key) => key.gesture === row.gesture)
    return {
      instance,
      title: device?.cells.find((cell) => cell.instance === instance)?.title ?? keyTitle(instance, undefined),
      lines: here.map((key) => ({ gesture: gestureOf(key.gesture), does: says(key.verb) })),
      doesMore: device?.rows.some((row) => row.instance === instance && (isHere(row) ? row.rules.length > 0 : busy(row))) ?? false,
    }
  })
}

function othersOn(device: KeysOfADevice | undefined, here: readonly KeyInRoom[]): string[] {
  const free = device?.cells.filter(({ instance }) => !here.some((key) => key.instance === instance)) ?? []
  return free.filter(({ instance }) => device?.rows.some((row) => row.instance === instance && busy(row))).map(({ title }) => title)
}

type NameOf = (short: number) => string | null | undefined

export function devicesInRoom(keys: readonly RoomKey[], devices: readonly KeysOfADevice[], nameOf: NameOf, says: Says = roomText): DeviceInRoom[] {
  return unique(keys.map((key) => key.short_address)).map((short) => {
    const device = devices.find((one) => one.short === short)
    const held = keysOn(device, keys.filter((key) => key.short_address === short), says)
    return { short, name: calledBy(short, device?.name ?? nameOf(short)), keys: held, others: othersOn(device, held) }
  })
}

export const listText = (titles: readonly string[]) =>
  titles.length < 2 ? titles.join() : `${titles.slice(0, -1).join(', ')} and ${titles[titles.length - 1]}`

const counted = (count: number) => `${count} ${count === 1 ? 'key' : 'keys'}`

function named(devices: readonly DeviceInRoom[], wanted: (key: KeyInRoom) => boolean): { count: number; text: string } {
  const held = devices.map(({ name, keys }) => ({ name, titles: keys.filter(wanted).map(({ title }) => title) })).filter(({ titles }) => titles.length > 0)
  return { count: held.reduce((sum, { titles }) => sum + titles.length, 0), text: held.map(({ name, titles }) => `${name}, ${listText(titles)}`).join('; ') }
}

export function silentKeys(devices: readonly DeviceInRoom[], what = 'room'): { title: string; text: string } | null {
  const silent = named(devices, (key) => !key.doesMore)
  const partly = named(devices, (key) => key.doesMore)
  if (silent.count === 0 && partly.count === 0) return null
  const lose = partly.count === 1 ? 'loses' : 'lose'
  if (silent.count === 0) return { title: `${counted(partly.count)} ${lose} this ${what}`, text: `${partly.text}; the other actions stay` }
  const rest = partly.count === 0 ? '' : `; ${partly.text} ${lose} only this ${what}`
  return { title: `${counted(silent.count)} will do nothing`, text: silent.text + rest }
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
  if (first.room) return lowerFirst(workSentence(first, names))
  return hasWork(first) ? lowerFirst(workText(first, names)) : `${first.rules.length === 1 ? 'rule' : 'rules'} ${rulesText(first.rules)}`
}

export function linksInNoRoom(devices: readonly KeysOfADevice[], names: KeyNames): DeviceLink[] {
  return devices.flatMap((device) => {
    const free = device.cells.flatMap(({ instance, title }) => {
      const rows = device.rows.filter((row) => row.instance === instance && busy(row))
      return rows.length > 0 && rows.every((row) => (row.room?.room_id ?? null) === null && (row.master ?? null) === null) ? [{ title, rows }] : []
    })
    const link = (text: string) => ({ short: device.short, name: calledBy(device.short, device.name), text })
    if (free.length <= FEW_KEYS) return free.map(({ title, rows }) => link(`${title}, ${doesOnKey(rows, names)}`))
    return [link(`${free.map(({ title }) => title).join(', ')}, other actions`)]
  })
}

export function takenText(row: KeyRow | undefined, isLed: boolean, names: KeyNames): string | null {
  if (!row || isLed) return null
  if (hasWork(row)) return workSentence(row, names)
  const own = row.without_controller?.action ?? null
  return own === null ? null : `${[deedText(own, names), ...deedTargets(own, names)].join(', ')} when the controller is silent`
}

export function ledBody(work: Pick<KeySaveBody, 'room' | 'master'>, held: KeyRow | undefined, replace: boolean): KeySaveBody {
  if (!replace) return work
  const stands = held?.without_controller ? { without_controller: { same: true } as const } : {}
  return { ...work, replace, ...stands }
}

export function comesOn(room: Pick<Room, 'rows'>): boolean {
  return room.rows.some((row) => row.usual !== null)
}

export const waysOf = (room: Pick<Room, 'rows'>) => (comesOn(room) ? WAYS : WAYS.filter(([way]) => way === 'off'))

export function choiceToOffer(gesture: string, led: RoomVerb | null): RoomChoice {
  if (led !== null) return roomChoice({ room_id: null, verb: led })
  return gesture === HOLD ? 'room_dim' : 'room'
}

export function verbToOffer(room: Pick<Room, 'rows'>, led: RoomVerb | null): RoomVerb {
  const ways = waysOf(room)
  const stands = led !== null && !dimsTheRoom(led) && !turnsTheNight(led) && ways.some(([way]) => way === wayOf(led))
  return stands ? led : (ways[0]?.[0] ?? 'off')
}

export interface Led {
  what: 'room' | 'master switch'
  keys: readonly RoomKey[]
  notYet: string | null
  noKeys: string
  ways: readonly (readonly [Way, string])[]
  isARoom: boolean
  verbOf: (row: KeyRow | undefined) => RoomVerb | null
  offer: (led: RoomVerb | null) => RoomVerb
  body: (verb: RoomVerb) => Pick<KeySaveBody, 'room' | 'master'>
  says: Says
}

export function ledRoom(room: Pick<Room, 'id' | 'rows' | 'keys'>): Led {
  return {
    what: 'room',
    keys: room.keys,
    notYet: room.rows.length === 0 ? 'A key can be added once the room holds a light.' : null,
    noKeys: `No key switches this room yet.${comesOn(room) ? '' : ' Nothing here comes on, so a key can only put it out or dim it.'}`,
    ways: waysOf(room),
    isARoom: true,
    verbOf: (row) => (row?.room?.room_id === room.id ? row.room.verb : null),
    offer: (led) => verbToOffer(room, led),
    body: (verb) => ({ room: { room_id: room.id, verb } }),
    says: roomText,
  }
}

export function ledMaster(master: MasterSwitch, masters: readonly MasterSwitch[]): Led {
  const ways = comesOnBy(stepsOf(master, masters)) ? WAYS : WAYS.filter(([way]) => way === 'off')
  return {
    what: 'master switch',
    keys: master.keys,
    notYet: master.rows.length === 0 ? 'A key can be added once the list holds a row.' : null,
    noKeys: 'No key turns this master switch yet.',
    ways,
    isARoom: false,
    verbOf: (row) => (row?.master?.master_id === master.id ? row.master.verb : null),
    offer: (led) => (led !== null && ways.some(([way]) => way === led) ? led : ways[0][0]),
    body: (verb) => ({ master: { master_id: master.id, verb } }),
    says: masterText,
  }
}

export function emptyText({ notYet, noKeys }: Pick<Led, 'notYet' | 'noKeys'>, wall: { all: readonly unknown[]; read: boolean; error: string | null }): string {
  if (notYet !== null) return notYet
  if (wall.error !== null || !wall.read) return notYetText('the buttons', wall.error)
  return wall.all.length === 0 ? 'No button is known yet. Find them on the page Input devices.' : noKeys
}
