import type { KeyRow, KeySaveBody, MasterSwitch, Room, RoomKey } from '../api/types.js'
import { gestureOf, hasWork, keyTitle, rowOf } from './key-view.js'
import { calledBy, listText } from './room-keys-view.js'
import type { KeysOfADevice } from './set-on-keys.js'

export interface ButtonCopy {
  key: RoomKey
  body: KeySaveBody
  isDue: (held: KeyRow) => boolean
}

export interface NotWritten {
  key: RoomKey
  name: string
  why: string
}

type Buttons = { devices: readonly KeysOfADevice[]; nameOf: (short: number) => string | null | undefined }

const CLEARED: KeySaveBody = { action: null, without_controller: { same: true } }

const waits = ({ button_copy }: RoomKey) => button_copy === 'older' || button_copy === 'missing'

const writesARoom = (id: number, key: RoomKey): ButtonCopy => ({
  key,
  body: { room: { room_id: id, verb: key.verb } },
  isDue: ({ room }) => room?.room_id === id && room.verb === key.verb,
})

const writesAMaster = (id: number, key: RoomKey): ButtonCopy => ({
  key,
  body: { master: { master_id: id, verb: key.verb } },
  isDue: ({ master }) => master?.master_id === id && master.verb === key.verb,
})

const clears = (key: RoomKey): ButtonCopy => ({
  key,
  body: CLEARED,
  isDue: (held) => !hasWork(held) && Boolean(held.without_controller?.action),
})

export const copiesOfRooms = (rooms: readonly Pick<Room, 'id' | 'keys'>[]): ButtonCopy[] =>
  rooms.flatMap(({ id, keys }) => keys.filter(waits).map((key) => writesARoom(id, key)))

export const copiesOfMasters = (masters: readonly Pick<MasterSwitch, 'id' | 'keys'>[]): ButtonCopy[] =>
  masters.flatMap(({ id, keys }) => keys.filter(waits).map((key) => writesAMaster(id, key)))

export function copiesToClear(keys: readonly RoomKey[], devices: readonly KeysOfADevice[], present: readonly number[] | null): ButtonCopy[] {
  const isGone = ({ short_address: short }: RoomKey) => present !== null && !present.includes(short)
  const hasNewWork = ({ short_address: short, instance, gesture }: RoomKey) => {
    const row = rowOf(devices.find((one) => one.short === short)?.rows ?? [], instance, gesture)
    return row !== undefined && hasWork(row)
  }
  return keys.filter((key) => waits(key) && !isGone(key) && !hasNewWork(key)).map(clears)
}

const isSameKey = (one: RoomKey, other: RoomKey) =>
  one.adapter_id === other.adapter_id && one.short_address === other.short_address && one.instance === other.instance && one.gesture === other.gesture

export const stillRefused = (refused: readonly NotWritten[], copies: readonly ButtonCopy[]) =>
  refused.filter(({ key }) => copies.some((copy) => isSameKey(copy.key, key)))

const shortsOf = (copies: readonly ButtonCopy[]) => [...new Set(copies.map(({ key }) => key.short_address))]

export const buttonNames = (copies: readonly ButtonCopy[], { devices, nameOf }: Buttons): string =>
  listText(shortsOf(copies).map((short) => calledBy(short, devices.find((one) => one.short === short)?.name ?? nameOf(short))))

function counted(copies: readonly ButtonCopy[], one: string, more: string): string {
  const count = shortsOf(copies).length
  return count === 1 ? `1 button ${one}` : `${count} buttons ${more}`
}

export function waitingTitle(copies: readonly ButtonCopy[]): string {
  const kinds = new Set(copies.map(({ key }) => key.button_copy))
  if (!kinds.has('older')) {
    const isOfRooms = copies.every(({ body }) => body.room !== undefined)
    return isOfRooms ? counted(copies, 'does not know its room', 'do not know their room') : counted(copies, 'does not know what it switches', 'do not know what they switch')
  }
  return kinds.has('missing') ? counted(copies, 'holds older levels or none', 'hold older levels or none') : counted(copies, 'holds older levels', 'hold older levels')
}

export const leftTitle = (copies: readonly ButtonCopy[]) => counted(copies, 'still switches what was deleted', 'still switch what was deleted')

export const writeText = (copies: readonly ButtonCopy[], word: 'Write to' | 'Clear') =>
  shortsOf(copies).length === 1 ? `${word} the button` : `${word} the buttons`

function keyName({ short_address, instance, gesture }: RoomKey, buttons: Buttons): string {
  const device = buttons.devices.find((one) => one.short === short_address)
  const title = device?.cells.find((cell) => cell.instance === instance)?.title ?? keyTitle(instance, undefined)
  return `${calledBy(short_address, device?.name ?? buttons.nameOf(short_address))}, ${title}, ${gestureOf(gesture)[1]}`
}

export async function writeEach(
  copies: readonly ButtonCopy[],
  buttons: Buttons,
  write: (copy: ButtonCopy) => Promise<string | null>,
  begun: (index: number) => void,
): Promise<{ written: RoomKey[]; refused: NotWritten[] }> {
  const done: { written: RoomKey[]; refused: NotWritten[] } = { written: [], refused: [] }
  for (const [index, copy] of copies.entries()) {
    begun(index)
    const why = await write(copy)
    if (why === null) done.written.push(copy.key)
    else done.refused.push({ key: copy.key, name: keyName(copy.key, buttons), why })
  }
  return done
}
