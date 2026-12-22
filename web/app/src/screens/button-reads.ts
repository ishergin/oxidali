import type { InputButton } from '../api/types.js'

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
