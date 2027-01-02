export interface BlindTouch {
  isHeld: boolean
  isMoved: boolean
}

export type BlindEvent = 'press' | 'move' | 'release' | 'enter' | 'leave'

export const UNTOUCHED: BlindTouch = { isHeld: false, isMoved: false }

const SENDS: Partial<Record<BlindEvent, keyof BlindTouch>> = { release: 'isHeld', enter: 'isMoved' }

export function blindStep(touch: BlindTouch, event: BlindEvent): { touch: BlindTouch; sends: boolean } {
  const need = SENDS[event]
  const sends = need !== undefined && touch[need]
  if (sends || event === 'leave') return { touch: UNTOUCHED, sends }
  if (event === 'press') return { touch: { ...touch, isHeld: true }, sends }
  return { touch: event === 'move' ? { ...touch, isMoved: true } : touch, sends }
}
