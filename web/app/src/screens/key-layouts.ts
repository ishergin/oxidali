import type { ButtonDeed, ButtonStep, InputDeviceSummary, KeyAction, KeyRow, KeyStep, KeyTarget, Room, RoomVerb } from '../api/types.js'
import { DEFAULT_MIREK, type SimpleDeed, WHITE, deedOf, hasWork } from './key-view.js'

export type Layout = 'one_room' | 'four_rooms' | 'up_and_down'
export type Planned = KeyRow & { without_controller: NonNullable<KeyRow['without_controller']>; follows?: true }
export interface RoomSpot {
  scope: 'room'
  id: number
  lights: KeyTarget[]
}
export type Spot = KeyTarget | RoomSpot

const PRESS = 'short_press'
const HOLD = 'long_press_start'
const DEFAULT_LEVEL = 200
const FIRST_SCENES = [0, 1]
const MAX_LIGHTS = 8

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

const follower = (action: ButtonDeed | null) => ({ same: true, simpler: false, outdated: false, unknown_lamp: false, action })

function planned(instance: number, gesture: string, action: KeyAction, target: KeyTarget): Planned {
  const place = placeOf(target)
  const without_controller = follower(place === null ? null : aloneOf(action, place))
  return { instance, gesture, action, room: null, events_ready: true, without_controller, rules: [] }
}

const unwritten = (instance: number, gesture: string, work: Pick<KeyRow, 'action' | 'room'>): Planned => ({
  instance,
  gesture,
  ...work,
  events_ready: true,
  without_controller: follower(null),
  rules: [],
  follows: true,
})

const lightsOf = (spot: Spot) => (spot.scope === 'room' ? spot.lights.slice(0, MAX_LIGHTS) : [spot])
const repeated = (command: KeyStep['command'], lights: readonly KeyTarget[]): KeyAction => ({
  kind: 'commands',
  depends_on: null,
  lit: lights.map((target) => ({ command, target })),
  dark: [],
  repeats: true,
})

function lights(instance: number, gesture: string, spot: Spot, act: (targets: KeyTarget[]) => KeyAction): Planned {
  const action = act(lightsOf(spot))
  return spot.scope === 'room' ? unwritten(instance, gesture, { action, room: null }) : planned(instance, gesture, action, spot)
}

type Way = Exclude<RoomVerb, 'usual_on' | 'good_night' | 'good_morning'>

function wayAction(way: Way, targets: KeyTarget[]): KeyAction {
  if (way === 'toggle') return { kind: way, targets, level: null }
  return way === 'on' ? { kind: way, targets, level: DEFAULT_LEVEL } : { kind: way, targets }
}

function leads(instance: number, gesture: string, spot: Spot, verb: Way): Planned {
  if (spot.scope === 'room') return unwritten(instance, gesture, { action: null, room: { room_id: spot.id, verb } })
  return planned(instance, gesture, wayAction(verb, [spot]), spot)
}

const aKeyForARoom = (instance: number, spot: Spot): Planned[] => [leads(instance, PRESS, spot, 'toggle'), leads(instance, HOLD, spot, 'dim')]

function scenesOf(spot: Spot, scenes: readonly number[], first: number): Planned[] {
  const scenic = lightsOf(spot).filter((target) => target.scope !== 'cluster_channel')
  if (scenic.length === 0) return []
  return scenes.map((scene, index) => lights(first + index, PRESS, spot, () => ({ kind: 'scene', targets: scenic, scene })))
}

export function roomSpots(rooms: readonly Room[]): { spot: RoomSpot; name: string }[] {
  return rooms.flatMap(({ id, name, rows }) => {
    const lit = rows.filter((row) => row.usual !== null).map((row) => row.target)
    return lit.length > 0 ? [{ spot: { scope: 'room' as const, id, lights: lit }, name }] : []
  })
}

export function twoScenes(names: ReadonlyMap<number, string>): number[] {
  const named = [...names].filter(([, name]) => name !== '').map(([scene]) => scene)
  return [...named, ...FIRST_SCENES.filter((scene) => !named.includes(scene))].slice(0, FIRST_SCENES.length)
}

export function planOf(layout: Layout, rooms: readonly Spot[], room: Spot, everything: KeyTarget, scenes: readonly number[]): Planned[] {
  const allOff = (instance: number, gesture: string) => leads(instance, gesture, everything, 'off')
  switch (layout) {
    case 'one_room':
      return [...aKeyForARoom(0, room), ...scenesOf(room, scenes, 1), leads(3, PRESS, room, 'off'), allOff(3, HOLD)]
    case 'four_rooms': {
      const from = Math.max(rooms.findIndex((one) => JSON.stringify(one) === JSON.stringify(room)), 0)
      const four = [...rooms.slice(from), ...rooms.slice(0, from)].slice(0, 4)
      return four.flatMap((one, instance) => aKeyForARoom(instance, one))
    }
    case 'up_and_down':
      return [
        leads(0, PRESS, room, 'on'),
        lights(0, HOLD, room, (targets) => repeated('on_and_step_up', targets)),
        ...scenesOf(room, scenes.slice(0, 1), 1),
        leads(2, PRESS, room, 'off'),
        lights(2, HOLD, room, (targets) => repeated('step_down', targets)),
        allOff(3, PRESS),
      ]
  }
}

export function sameKeys(rows: readonly KeyRow[]): Planned[] {
  const set = rows.filter((row) => hasWork(row) || (row.without_controller?.action ?? null) !== null)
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
