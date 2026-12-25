import type { InputButton } from '../api/types.js'
import { ago } from '../format.js'
import { pauseText } from './button-view.js'

export type Buttons = ReadonlyMap<number, InputButton>

export const NO_BUTTONS: Buttons = new Map()

const NOT_FOUND = 404

function denied(error: unknown): boolean {
  return (error as { status?: number } | null)?.status === NOT_FOUND
}

export async function readButtons(
  addresses: number[],
  held: Buttons,
  ask: (short: number) => Promise<InputButton>,
  superseded: () => boolean,
): Promise<Buttons> {
  const buttons = new Map<number, InputButton>()
  for (const short of addresses) {
    if (superseded()) return held
    const button = await ask(short).catch((error) => (denied(error) ? undefined : held.get(short)))
    if (button) buttons.set(short, button)
  }
  return buttons
}

export type Reading = 'idle' | 'asking' | { failed: string; since: number | null }

export function askBlock(button: InputButton | undefined): string | null {
  if (button === undefined) return 'Whether this button answers is not known yet'
  if (button.presence.link === 'paused') return `The button is not asked now: ${pauseText(button) ?? 'paused'}`
  return button.presence.link === 'not_answering' ? 'The button does not answer' : null
}

export function wasNotRead(reading: Reading, readAt: number | null): string | null {
  if (typeof reading !== 'object') return null
  const readSince = readAt !== null && reading.since !== null && readAt > reading.since
  return readSince ? null : reading.failed
}

export interface ReadingPorts {
  ask: (wanted: () => boolean) => Promise<string | null>
  reload: () => Promise<unknown>
  now: () => number | null
  show: (reading: Reading) => void
}

export function buttonReader(ports: () => ReadingPorts) {
  let turn = 0
  const read = async () => {
    const mine = ++turn
    const wanted = () => turn === mine
    const since = ports().now()
    ports().show('asking')
    const failed = await ports().ask(wanted)
    if (!wanted()) return
    await ports().reload()
    if (wanted()) ports().show(failed === null ? 'idle' : { failed, since })
  }
  const leave = () => {
    turn++
    ports().show('idle')
  }
  return { read, leave }
}

export function readingLine(reading: Reading, readAt: number | null): string {
  if (reading === 'asking') return 'Reading from the button…'
  const why = wasNotRead(reading, readAt)
  if (why === null) return readAt === null ? 'Never read' : `Read from the button ${ago(readAt)}`
  return `Not read: ${why}.${readAt === null ? '' : ` Shown as it was ${ago(readAt)}.`}`
}
