import type { InputButton } from '../api/types.js'
import { ago } from '../format.js'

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

export type Reading = 'idle' | 'asking' | { failed: string }

export const wasNotRead = (reading: Reading): string | null => (typeof reading === 'object' ? reading.failed : null)

export function mayBeAsked(button: InputButton | undefined): boolean {
  return button !== undefined && button.presence.link !== 'not_answering'
}

export function askBlock(button: InputButton | undefined): string | null {
  if (button === undefined) return 'Whether this button answers is not known yet'
  return mayBeAsked(button) ? null : 'The button does not answer'
}

export function readingLine(reading: Reading, readAt: number | null): string {
  if (reading === 'asking') return 'Reading from the button…'
  const why = wasNotRead(reading)
  if (why === null) return readAt === null ? 'Never read' : `Read from the button ${ago(readAt)}`
  return `Not read: ${why}.${readAt === null ? '' : ` Shown as it was ${ago(readAt)}.`}`
}
