import type { ButtonMode, InputDeviceDetail, InputDeviceSummary, KeyRow } from '../api/types.js'
import { type KeyNames, actionText, keyCells, rowOf, targetsText } from './key-view.js'

const PRESSED_OR_TURNED = [1, 2]

export interface KeysOfADevice {
  short: number
  name: string | null
  cells: { instance: number; title: string; gestures: (readonly [string, string])[] }[]
  rows: readonly KeyRow[]
}

export interface SetOnAKey {
  short: number
  key: string
  does: string
}

export interface KeyReads {
  device: (short: number) => Promise<Pick<InputDeviceDetail, 'name' | 'instances'>>
  mode: (short: number) => Promise<{ works: ButtonMode | null; wiring: Parameters<typeof keyCells>[1] }>
  keys: (short: number) => Promise<readonly KeyRow[]>
}

type Row = Pick<InputDeviceSummary, 'short_address' | 'product'>

async function keysOf(row: Row, reads: KeyReads): Promise<KeysOfADevice | null> {
  const short = row.short_address
  const { works, wiring } = row.product === 'db4b' ? await reads.mode(short) : { works: null, wiring: undefined }
  if (works === 'autonomous') return null
  const rows = (await reads.keys(short)).filter((key) => key.action !== null)
  if (rows.length === 0) return null
  const { name, instances } = await reads.device(short)
  const cells = keyCells(instances.filter(({ instance_type: type }) => type !== null && PRESSED_OR_TURNED.includes(type)), wiring, rows)
  return { short, name, rows, cells: cells.map(({ instance, title, gestures }) => ({ instance, title, gestures: gestures.map(([gesture, label]) => [gesture, label] as const) })) }
}

export interface FoundOnKeys {
  devices: KeysOfADevice[]
  unread: number[]
}

export async function readSetOnKeys(rows: readonly Row[], reads: KeyReads): Promise<FoundOnKeys> {
  const found: FoundOnKeys = { devices: [], unread: [] }
  for (const row of rows) {
    try {
      const keys = await keysOf(row, reads)
      if (keys) found.devices.push(keys)
    } catch {
      found.unread.push(row.short_address)
    }
  }
  return found
}

export const unreadText = (unread: readonly number[]) =>
  unread.length === 0 ? null : `The keys of ${unread.map((short) => `SA ${short}`).join(', ')} could not be read.`

export function setOnKeys(devices: readonly KeysOfADevice[], names: KeyNames): SetOnAKey[] {
  return devices.flatMap(({ short, name, cells, rows }) =>
    cells.flatMap(({ instance, title, gestures }) =>
      gestures.flatMap(([gesture, label]) => {
        const action = rowOf(rows, instance, gesture)?.action
        if (!action) return []
        const does = action.kind === 'all_off' ? [actionText(action, names)] : [actionText(action, names), ...targetsText(action, names)]
        return [{ short, key: `${name || `SA ${short}`}: ${title} ${label}`, does: does.join(', ') }]
      }),
    ),
  )
}
