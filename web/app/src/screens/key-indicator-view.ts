import type { ClusterRecordItem, InputDeviceDetail, InputInstance, KeyAction, KeyIndicator, KeyIndicatorBody, KeyIndicatorMode, KeyRow, KeyTarget, RuleJson } from '../api/types.js'
import { rowOf } from './key-view.js'

export const PRESS = 'short_press'
const FULL_BRIGHTNESS = 255
const ENTIRE_PERCENT = 100

export const INDICATOR_MODES: readonly (readonly [KeyIndicatorMode, string])[] = [
  ['none', 'Off'],
  ['light', 'The light'],
  ['own', 'Its own on / off'],
]

export const INDICATOR_GESTURES: readonly (readonly [string, string])[] = [
  [PRESS, 'press'],
  ['double_press', 'press twice'],
  ['long_press_start', 'hold'],
]

export const EVERY_LAMP = 'every_lamp'
export type Followed = KeyTarget | typeof EVERY_LAMP

export function channelAmong(lamps: readonly Followed[]): number | null {
  const ids = lamps.map((lamp) => (lamp !== EVERY_LAMP && lamp.scope === 'cluster_channel' ? lamp.id : null))
  return ids.find((id) => id !== null) ?? null
}

const unique = (targets: KeyTarget[]) =>
  targets.filter((target, index) => targets.findIndex((one) => JSON.stringify(one) === JSON.stringify(target)) === index)

export function followed(action: KeyAction | null | undefined): Followed[] {
  if (!action) return []
  if (action.kind === 'all_off') return [EVERY_LAMP]
  if (action.kind === 'next_scene' && action.targets.length === 0) return [EVERY_LAMP]
  if (action.kind !== 'commands') return action.targets
  const asked = action.depends_on === null ? [] : [action.depends_on]
  const steps = [...action.lit, ...action.dark].flatMap((step) => (step.target ? [step.target] : []))
  return unique([...asked, ...steps])
}

export interface KeyLight {
  instance: number
  rows: readonly KeyRow[]
}

export const lampsOf = ({ instance, rows }: KeyLight, gesture: string) => followed(rowOf(rows, instance, gesture)?.action)

export function gestureWithLamps(key: KeyLight, wanted: string): string | null {
  const gestures = [wanted, ...INDICATOR_GESTURES.map(([gesture]) => gesture)]
  return gestures.find((gesture) => lampsOf(key, gesture).length > 0) ?? null
}

export function bodyFor(mode: KeyIndicatorMode, key: KeyLight, wanted: string): KeyIndicatorBody | null {
  if (mode === 'none') return { mode }
  const gesture = mode === 'light' ? gestureWithLamps(key, wanted) : wanted
  return gesture === null ? null : { mode, gesture }
}

export function shownText(lit: boolean | null): string {
  if (lit === null) return 'not known yet'
  return lit ? 'lit now' : 'dark now'
}

const TURNS_IT_OFF: ReadonlySet<string | undefined> = new Set(['toggle', 'night', 'off', 'all_off'])

export function lightHint(row: Pick<KeyRow, 'action' | 'room' | 'master'> | undefined): string {
  const { action = null, room = null, master = null } = row ?? {}
  const means = TURNS_IT_OFF.has(room?.verb ?? master?.verb ?? action?.kind) ? 'Lit means that the next press turns the light off.' : 'Lit means that the light is on.'
  return followed(action).length > 1 ? `${means} The first one whose state is known decides.` : means
}

export const SHARED = 'Every key on it, on any controller, shows the same.'
export const NOT_SHARED = 'Known to this controller alone and off after its restart. A switch made on Cluster shares it with keys on other controllers.'

export const ONLY_THIS_KEY = 'this'

export function shareChoices(switches: readonly ClusterRecordItem[], channel: number | undefined): (readonly [string, string])[] {
  const held = switches.map(({ number, name }) => [String(number), `switch «${name || number}»`] as const)
  const gone = channel !== undefined && !switches.some(({ number }) => number === channel)
  const lost = gone ? [[String(channel), `channel ${channel}, no such switch now`] as const] : []
  return [[ONLY_THIS_KEY, 'nothing, only this key'], ...held, ...lost]
}

export function silentText(nodes: readonly number[]): string | null {
  if (nodes.length === 0) return null
  if (nodes.length === 1) return `Node ${nodes[0]} does not answer: its lamps do not count until it is back.`
  return `Nodes ${nodes.join(', ')} do not answer: their lamps do not count until they are back.`
}

const LIGHTS_AN_INDICATOR: ReadonlySet<unknown> = new Set(['input_feedback_on', 'input_feedback_off'])

interface OnTheBus {
  adapter: number
  short: number
  instance: number
}

function drives(part: unknown, key: OnTheBus): boolean {
  if (Array.isArray(part)) return part.some((one) => drives(one, key))
  if (part === null || typeof part !== 'object') return false
  const { kind, input } = part as { kind?: unknown; input?: { adapter_id: number; device_short_address: number; instance_number: number } }
  if (!LIGHTS_AN_INDICATOR.has(kind) || !input) return Object.values(part).some((one) => drives(one, key))
  return input.adapter_id === key.adapter && input.device_short_address === key.short && input.instance_number === key.instance
}

export function rulesOnTheIndicator(rules: readonly RuleJson[], key: OnTheBus): string[] {
  return rules.filter((rule) => rule.enabled && drives(rule.actions, key)).map((rule) => rule.name)
}

export function bothLightIt(rules: readonly string[]): string | null {
  if (rules.length === 0) return null
  const names = rules.map((name) => `«${name}»`).join(', ')
  return rules.length === 1
    ? `${names} in the rules lights this indicator too: it shows whichever came last.`
    : `${names} in the rules light this indicator too: it shows whichever came last.`
}

export function hasNoLeds({ instances }: Pick<InputDeviceDetail, 'instances'>, instance: number): boolean {
  const { probed, present } = instances.find((one) => one.instance_number === instance)?.feedback ?? { probed: true, present: false }
  return probed && !present
}

export type Brightness = 'active_brightness' | 'inactive_brightness'

export const withLeds = (instances: readonly InputInstance[]) => instances.filter(({ feedback }) => feedback.present)

export const brightnessText = (value: number | null) =>
  value === null ? 'not read' : `${Math.round((value * ENTIRE_PERCENT) / FULL_BRIGHTNESS)} %`

export const BRIGHTNESS_MAX = FULL_BRIGHTNESS

export function sameOnEvery<T>(values: readonly T[]): T | null {
  return values.length > 0 && values.every((value) => value === values[0]) ? values[0] : null
}

export const indicatorOf = (indicators: readonly KeyIndicator[], instance: number) => indicators.find((one) => one.instance === instance)
