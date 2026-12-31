import type { KeyAction, KeyStep, KeyTarget, RoomVerb } from '../api/types.js'

export type OneWay = Extract<RoomVerb, 'dim_up' | 'dim_down'>
export type Dims = OneWay | 'dim'

const DIMS: readonly RoomVerb[] = ['dim_up', 'dim_down', 'dim']
const DARK_AT: Record<OneWay, string | null> = { dim_up: 'on_and_step_up', dim_down: null }

export const LIT_AT: Record<OneWay, string> = { dim_up: 'up', dim_down: 'down' }
export const ONE_WAY_TEXT: Record<OneWay, string> = { dim_up: 'Dim up', dim_down: 'Dim down' }

export const dimsTheRoom = (verb: RoomVerb): verb is Dims => DIMS.includes(verb)

const each = (command: string, targets: readonly KeyTarget[]): KeyStep[] => targets.map((target) => ({ command, target }))

export function oneWayAction(way: OneWay, targets: readonly KeyTarget[]): KeyAction {
  const dark = DARK_AT[way]
  const lit = targets.length > 0 ? each(LIT_AT[way], targets) : [{ command: LIT_AT[way] }]
  const asksFirst = dark !== null && targets.length > 0
  return { kind: 'commands', depends_on: asksFirst ? targets[0] : null, lit, dark: asksFirst ? each(dark, targets) : [], repeats: true }
}

const alike = (one: unknown, other: unknown) => JSON.stringify(one) === JSON.stringify(other)

export function lampsOf<T extends object>(steps: readonly { target?: T }[]): T[] {
  const named = steps.flatMap((step) => (step.target ? [step.target] : []))
  return named.filter((target, at) => named.findIndex((one) => alike(one, target)) === at)
}

const told = (steps: readonly KeyStep[]) => steps.map(({ command, target }) => [command, target])

export function oneWayOf(action: KeyAction | null): { way: OneWay; targets: KeyTarget[] } | null {
  if (action?.kind !== 'commands' || !action.repeats) return null
  const command = action.lit[0]?.command
  const way = (['dim_up', 'dim_down'] as const).find((one) => LIT_AT[one] === command)
  if (way === undefined) return null
  const targets = lampsOf(action.lit)
  const again = oneWayAction(way, targets)
  const parts = (one: KeyAction) => (one.kind === 'commands' ? [one.depends_on, told(one.lit), told(one.dark)] : [])
  return alike(parts(again), parts(action)) ? { way, targets } : null
}
