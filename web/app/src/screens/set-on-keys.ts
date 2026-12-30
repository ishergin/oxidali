import type { ButtonMode, InputDeviceDetail, InputDeviceSummary, KeyRow } from '../api/types.js'
import { type KeyCell, type KeyNames, hasWork, keyCells, rowOf, workSentence } from './key-view.js'

const PRESSED_OR_TURNED = [1, 2]

export interface KeysOfADevice {
  short: number
  name: string | null
  cells: KeyCell[]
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

export type Shown = (row: KeyRow) => boolean

const ANOTHER_MAKER = { works: null, wiring: undefined }

const worksOf = ({ short_address: short, product }: Row, reads: KeyReads) =>
  product === 'db4b' ? reads.mode(short) : Promise.resolve(ANOTHER_MAKER)

async function cellsOf(short: number, wiring: Parameters<typeof keyCells>[1], reads: KeyReads, rows: readonly KeyRow[]) {
  const { name, instances } = await reads.device(short)
  return { name, cells: keyCells(instances.filter(({ instance_type: type }) => type !== null && PRESSED_OR_TURNED.includes(type)), wiring, rows) }
}

export async function readCells(row: Row, reads: KeyReads): Promise<KeyCell[]> {
  const { wiring } = await worksOf(row, reads)
  return (await cellsOf(row.short_address, wiring, reads, [])).cells
}

async function keysOf(row: Row, reads: KeyReads, shown: Shown): Promise<KeysOfADevice | null> {
  const short = row.short_address
  const { works, wiring } = await worksOf(row, reads)
  if (works === 'autonomous') return null
  const rows = (await reads.keys(short)).filter(shown)
  if (rows.length === 0) return null
  return { short, rows, ...(await cellsOf(short, wiring, reads, rows)) }
}

export interface FoundOnKeys {
  devices: KeysOfADevice[]
  unread: number[]
}

export async function readSetOnKeys(rows: readonly Row[], reads: KeyReads, shown: Shown = hasWork): Promise<FoundOnKeys> {
  const found: FoundOnKeys = { devices: [], unread: [] }
  for (const row of rows) {
    try {
      const keys = await keysOf(row, reads, shown)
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
        const row = rowOf(rows, instance, gesture)
        if (!row || !hasWork(row)) return []
        return [{ short, key: `${name || `SA ${short}`}: ${title} ${label}`, does: workSentence(row, names) }]
      }),
    ),
  )
}
