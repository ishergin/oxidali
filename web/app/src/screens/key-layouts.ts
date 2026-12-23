import type { ButtonDeed, ButtonStep, InputDeviceSummary, KeyAction, KeyRow, KeyStep, KeyTarget } from '../api/types.js'
import { DEFAULT_MIREK, type SimpleDeed, WHITE, deedOf } from './key-view.js'

export type Layout = 'one_room' | 'four_rooms' | 'up_and_down'
export type Planned = KeyRow & { without_controller: NonNullable<KeyRow['without_controller']> }

const PRESS = 'short_press'
const HOLD = 'long_press_start'
const DEFAULT_LEVEL = 200
const FIRST_SCENES = [0, 1]

export const LAYOUTS: readonly (readonly [Layout, string, string])[] = [
  ['one_room', 'One room', 'press for on/off, hold to dim; two scenes; all off'],
  ['four_rooms', 'Four rooms', 'a key for each, from the chosen one on: press for on/off, hold to dim'],
  ['up_and_down', 'Up and down', 'left keys: on and brighter, off and darker; right keys: a scene, all off'],
]

type Place = NonNullable<ButtonStep['target']>

function placeOf(target: KeyTarget): Place | null {
  if (target.scope === 'broadcast') return { scope: 'broadcast' }
  return target.scope === 'group' ? { scope: 'group', address: target.id } : null
}

const simple = (kind: SimpleDeed['kind'], place: Place, level: number | null = null, scene = 0): ButtonDeed =>
  deedOf({ kind, targets: [place], ask: place, level, scene, mirek: DEFAULT_MIREK, rgb: WHITE })

function aloneOf(action: KeyAction, place: Place): ButtonDeed | null {
  switch (action.kind) {
    case 'toggle':
    case 'on':
      return simple(action.kind, place, action.level)
    case 'off':
    case 'dim':
      return simple(action.kind, place)
    case 'scene':
      return simple('scene', place, null, action.scene)
    case 'commands': {
      const lit = action.lit.map(({ command }) => ({ command, target: place }) as ButtonStep)
      return { repeats: action.repeats, condition: { kind: 'always' }, lit, dark: [] }
    }
    default:
      return null
  }
}

function planned(instance: number, gesture: string, action: KeyAction, target: KeyTarget): Planned {
  const place = placeOf(target)
  const alone = place === null ? null : aloneOf(action, place)
  const without_controller = { same: true, simpler: false, outdated: false, unknown_lamp: false, action: alone }
  return { instance, gesture, action, events_ready: true, without_controller, rules: [] }
}

const press = (instance: number, action: KeyAction, target: KeyTarget) => planned(instance, PRESS, action, target)
const hold = (instance: number, action: KeyAction, target: KeyTarget) => planned(instance, HOLD, action, target)
const repeated = (command: KeyStep['command'], target: KeyTarget): KeyAction => ({
  kind: 'commands',
  depends_on: null,
  lit: [{ command, target }],
  dark: [],
  repeats: true,
})

function aKeyForARoom(instance: number, room: KeyTarget): Planned[] {
  const targets = [room]
  return [
    press(instance, { kind: 'toggle', targets, level: null }, room),
    hold(instance, { kind: 'dim', targets }, room),
  ]
}

export function twoScenes(names: ReadonlyMap<number, string>): number[] {
  const named = [...names].filter(([, name]) => name !== '').map(([scene]) => scene)
  return [...named, ...FIRST_SCENES.filter((scene) => !named.includes(scene))].slice(0, FIRST_SCENES.length)
}

export function planOf(layout: Layout, rooms: readonly KeyTarget[], room: KeyTarget, everything: KeyTarget, scenes: readonly number[]): Planned[] {
  const targets = [room]
  const scene = (instance: number, index: number) => press(instance, { kind: 'scene', targets, scene: scenes[index] }, room)
  const allOff: KeyAction = { kind: 'off', targets: [everything] }
  const off: KeyAction = { kind: 'off', targets }
  switch (layout) {
    case 'one_room':
      return [...aKeyForARoom(0, room), scene(1, 0), scene(2, 1), press(3, off, room), hold(3, allOff, everything)]
    case 'four_rooms': {
      const from = Math.max(rooms.findIndex((one) => JSON.stringify(one) === JSON.stringify(room)), 0)
      const four = [...rooms.slice(from), ...rooms.slice(0, from)].slice(0, 4)
      return four.flatMap((one, instance) => aKeyForARoom(instance, one))
    }
    case 'up_and_down':
      return [
        press(0, { kind: 'on', targets, level: DEFAULT_LEVEL }, room),
        hold(0, repeated('on_and_step_up', room), room),
        scene(1, 0),
        press(2, off, room),
        hold(2, repeated('step_down', room), room),
        press(3, allOff, everything),
      ]
  }
}

export function sameKeys(rows: readonly KeyRow[]): Planned[] {
  const set = rows.filter((row) => row.action !== null || (row.without_controller?.action ?? null) !== null)
  return set.flatMap((row) => (row.without_controller ? [{ ...row, without_controller: row.without_controller, rules: [], events_ready: true }] : []))
}

export function overlaid(rows: readonly KeyRow[], plan: readonly Planned[]): KeyRow[] {
  const covers = (row: KeyRow) => plan.some((one) => one.instance === row.instance && one.gesture === row.gesture)
  return [...rows.filter((row) => !covers(row)), ...plan]
}

type Row = Pick<InputDeviceSummary, 'short_address' | 'product'>

export function otherButtons<T extends Row>(rows: readonly T[], short: number): T[] {
  return rows.filter((row) => row.product === 'db4b' && row.short_address !== short)
}
