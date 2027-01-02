import type { KeyTarget, LightSource, MasterBody, MasterNight, MasterOff, MasterOn, MasterRow, MasterSwitch, MasterTarget, Room, RoomTarget } from '../api/types.js'
import type { OptionGroup } from '../components/options.js'
import { doorsOf, type SaveDoors } from '../components/save-view.js'
import { sourceKey, sourceKind, sourceName } from './company-view.js'
import { type KeyNames, masterCalled, secondsText } from './key-view.js'
import { ADAPTER, lightShare } from '../format.js'
import { type NameProblem, moved, nameProblems, rowOfField } from './list-draft.js'
import { START_LEVEL, pauseText } from './rooms-view.js'

const MS_PER_SECOND = 1000
const SECONDS_PER_MINUTE = 60
const USUAL_PAUSE_MS = 1000
const NIGHT_LIGHT_S = 20

export const NIGHT_LIGHT_MOST_S = 600

export type MasterDraft = Pick<MasterSwitch, 'name' | 'pause_ms' | 'night' | 'rows'>

export const BLANK: MasterDraft = { name: '', pause_ms: USUAL_PAUSE_MS, night: 'nowhere', rows: [] }

export const NIGHTS: readonly (readonly [MasterNight, string])[] = [
  ['nowhere', 'nowhere'],
  ['its_rooms', 'in its rooms'],
  ['whole_house', 'in the whole house'],
]

export const movedPlace = moved<MasterRow, MasterDraft>

export const MASTER_NAME_PROBLEMS = nameProblems('a master switch')

const isMaster = (target: MasterTarget): target is Extract<MasterTarget, { scope: 'master_switch' }> => target.scope === 'master_switch'

export const isRoom = (target: MasterTarget): target is Extract<MasterTarget, { scope: 'room' }> => target.scope === 'room'

const isLight = (target: MasterTarget): target is RoomTarget => !isMaster(target) && !isRoom(target)

export const placeKey = (target: MasterTarget) => (isMaster(target) ? JSON.stringify([target.scope, null, target.id]) : sourceKey(target))

export const placeName = (target: MasterTarget, names: KeyNames) => (isMaster(target) ? masterCalled(target.id, names) : sourceName(target, names))

export function placeBadge(target: MasterTarget): string {
  if (isMaster(target)) return 'master switch'
  return target.scope === 'group' || target.scope === 'cluster_channel' ? `${sourceKind(target)} ${target.id}` : sourceKind(target)
}

export function placeHref(target: MasterTarget): string | null {
  if (isMaster(target)) return `#/master-switches/${target.id}`
  return isRoom(target) ? `#/rooms/${target.id}` : null
}

export function masterBody({ name, pause_ms, night, rows }: MasterDraft, revision?: number): MasterBody {
  return { ...(revision !== undefined && { revision }), name: name.trim(), pause_ms, night, rows: rows.map(({ missing: _, ...row }) => row) }
}

export const isSameMaster = (one: MasterDraft, other: MasterDraft) => JSON.stringify(masterBody(one)) === JSON.stringify(masterBody(other))

export const draftOfMaster = ({ name, pause_ms, night, rows }: MasterDraft): MasterDraft => ({ name, pause_ms, night, rows })

export function withPlace(draft: MasterDraft, target: MasterTarget, isNightUnchosen: boolean): MasterDraft {
  const row: MasterRow = { target, off: { kind: 'off' }, on: { kind: 'by_the_table' }, pause_ms: null, missing: false }
  const becomesTheHouse = isNightUnchosen && isMaster(target) && draft.night === 'nowhere' && !draft.rows.some((one) => isMaster(one.target))
  return { ...draft, night: becomesTheHouse ? 'whole_house' : draft.night, rows: [...draft.rows, row] }
}

export const withoutPlace = (draft: MasterDraft, index: number): MasterDraft => ({ ...draft, rows: draft.rows.filter((_, at) => at !== index) })

export const withPlaceChange = (draft: MasterDraft, index: number, change: Partial<MasterRow>): MasterDraft => ({
  ...draft,
  rows: draft.rows.map((row, at) => (at === index ? { ...row, ...change } : row)),
})

export type OffKind = MasterOff['kind']
export type OnKind = MasterOn['kind']

const LEAVES = ['leave_alone', 'Leave alone'] as const

export function offChoices(target: MasterTarget, names: KeyNames): readonly (readonly [OffKind, string])[] {
  const off = ['off', isMaster(target) ? `As in ${placeName(target, names)}` : 'Off'] as const
  return isRoom(target) ? [off, ['night_light_first', 'Night light, then off'], LEAVES] : [off, LEAVES]
}

export function onChoices(target: MasterTarget, names: KeyNames, isInARoom: boolean): readonly (readonly [OnKind, string])[] {
  if (isMaster(target)) return [['by_the_table', `As in ${placeName(target, names)}`], LEAVES]
  const asItWas = ['as_it_was', 'On, as it was'] as const
  if (isRoom(target)) return [['by_the_table', 'On, from the table'], asItWas, LEAVES]
  return [['by_the_table', isInARoom ? 'On, from the table' : 'On, at its last level'], asItWas, ['at_level', 'On, at a level'], LEAVES]
}

export function offOf(kind: OffKind, held: MasterOff): MasterOff {
  if (kind === held.kind) return held
  return kind === 'night_light_first' ? { kind, seconds: NIGHT_LIGHT_S } : { kind }
}

export function onOf(kind: OnKind, held: MasterOn): MasterOn {
  if (kind === held.kind) return held
  return kind === 'at_level' ? { kind, level: START_LEVEL.usual } : { kind }
}

export function isInARoom(target: MasterTarget, rooms: readonly Room[], members: ReadonlyMap<number, readonly number[]>): boolean {
  if (!isLight(target)) return isRoom(target)
  const lampsOf = (light: RoomTarget) => (light.scope === 'group' ? (members.get(light.id) ?? []) : light.scope === 'virtual_lamp' ? [light.id] : [])
  const stand = rooms.flatMap(({ rows }) => rows)
  const lamps = lampsOf(target)
  return stand.some((row) => sourceKey(row.target) === sourceKey(target) || lampsOf(row.target).some((lamp) => lamps.includes(lamp)))
}

const NIGHT_LIGHT_SAYS = (seconds: number) => `night light for ${secondsText(seconds)}, then off`

export function rowSays({ target, off, on }: MasterRow, isInARoom: boolean): string {
  if (off.kind === 'leave_alone' && on.kind === 'leave_alone') return 'left alone'
  const goesOut = off.kind === 'leave_alone' ? 'not switched off' : off.kind === 'night_light_first' ? NIGHT_LIGHT_SAYS(off.seconds) : null
  const usual = isRoom(target) || isInARoom ? 'on from the table' : 'on at its last level'
  const comesOn = {
    by_the_table: isMaster(target) ? null : usual,
    as_it_was: 'on as it was',
    at_level: on.kind === 'at_level' ? `on at ${lightShare(on.level)}` : '',
    leave_alone: 'not switched on',
  }[on.kind]
  return [goesOut, comesOn].filter((part) => part !== null).join(', ') || 'as in its own list'
}

export const pauseSays = (ms: number) => (ms === 0 ? '' : `${pauseText(ms)} s`)

export const nightSays: Readonly<Record<MasterNight, string | null>> = {
  nowhere: null,
  its_rooms: 'Begins the night in its rooms',
  whole_house: 'Begins the night in the whole house',
}

export interface Step {
  target: LightSource
  off: MasterOff
  on: MasterOn
  pause_ms: number
  part: number | null
}

function stepsOfARow(row: MasterRow, pause_ms: number, masters: readonly MasterSwitch[], part: number | null): Step[] {
  const { target, off, on } = row
  if (!isMaster(target)) return [{ target, off, on, pause_ms, part }]
  const held = part === null ? masters.find(({ id }) => id === target.id) : undefined
  const steps = held?.rows.flatMap((one) => stepsOfARow(one, one.pause_ms ?? held.pause_ms, masters, held.id)) ?? []
  return steps.map((step, at) => ({
    ...step,
    off: off.kind === 'leave_alone' ? off : step.off,
    on: on.kind === 'leave_alone' ? on : step.on,
    pause_ms: at === steps.length - 1 ? pause_ms : step.pause_ms,
  }))
}

export const stepsOf = ({ rows, pause_ms }: MasterDraft, masters: readonly MasterSwitch[]): Step[] =>
  rows.flatMap((row) => stepsOfARow(row, row.pause_ms ?? pause_ms, masters, null))

export interface Bar {
  from_ms: number
  to_ms: number | null
  isNightLight: boolean
}

export interface Lane {
  step: Step
  bars: Bar[]
  says: string | null
}

export interface Run {
  lasts_ms: number
  lanes: Lane[]
}

const roomOf = ({ target }: Step, rooms: readonly Room[]) => (isRoom(target) ? rooms.find(({ id }) => id === target.id) : undefined)
const lit = (from_ms: number, to_ms: number | null, isNightLight = false): Bar => ({ from_ms, to_ms, isNightLight })
const endsAt = (lanes: readonly Lane[]) => Math.max(0, ...lanes.flatMap(({ bars }) => bars.map(({ from_ms, to_ms }) => to_ms ?? from_ms)))

export function runOut(steps: readonly Step[], rooms: readonly Room[]): Run {
  let [after, pause] = [0, 0]
  const lanes = steps.map((step): Lane => {
    const room = roomOf(step, rooms)
    if (step.off.kind === 'leave_alone') return { step, bars: [lit(0, null)], says: 'left alone' }
    if (isBare(step, rooms)) return { step, bars: [], says: 'no lights yet' }
    if (step.off.kind === 'off' && room?.rows.every(({ nightlight }) => nightlight)) return { step, bars: [], says: 'only nightlights, they stay on' }
    after += pause
    pause = step.pause_ms
    if (step.off.kind !== 'night_light_first' || !room?.rows.some(({ night }) => night !== null)) return { step, bars: [lit(0, after)], says: null }
    return { step, bars: [lit(0, after), lit(after, after + step.off.seconds * MS_PER_SECOND, true)], says: null }
  })
  return { lasts_ms: endsAt(lanes.filter(({ says }) => says === null)), lanes }
}

export function runOn(steps: readonly Step[], rooms: readonly Room[]): Run {
  let after: number | null = null
  const lanes = [...steps].reverse().map((step): Lane => {
    const room = roomOf(step, rooms)
    if (step.on.kind === 'leave_alone') return { step, bars: [], says: 'left alone' }
    if (room && room.rows.every(({ usual }) => usual === null)) return { step, bars: [], says: 'nothing in it comes on' }
    after = after === null ? 0 : after + step.pause_ms
    return { step, bars: [lit(after, null)], says: null }
  })
  return { lasts_ms: endsAt(lanes), lanes }
}

export function lastsSays(ms: number): string {
  if (ms === 0) return 'all at once'
  const seconds = ms / MS_PER_SECOND
  if (seconds < SECONDS_PER_MINUTE) return `${pauseText(ms)} s`
  const [minutes, rest] = [Math.floor(seconds / SECONDS_PER_MINUTE), Math.round(seconds % SECONDS_PER_MINUTE)]
  return rest === 0 ? `${minutes} min` : `${minutes} min ${rest} s`
}

const momentSays = (ms: number) => (ms === 0 ? 'at once' : `at ${lastsSays(ms)}`)

export function laneSays({ bars, says }: Lane): string {
  if (says !== null) return says
  const said = ({ from_ms, to_ms, isNightLight }: Bar) => {
    if (to_ms === null) return `on ${momentSays(from_ms)}`
    return isNightLight ? `night light ${momentSays(from_ms)}, off ${momentSays(to_ms)}` : `off ${momentSays(to_ms)}`
  }
  return bars.some(({ isNightLight }) => isNightLight) ? bars.filter(({ isNightLight }) => isNightLight).map(said).join(', ') : bars.map(said).join(', ')
}

const TICKS_S = [1, 2, 5, 10, 20, 30, 60, 120, 300, 600, 1200]
const MOST_TICKS = 7
const ROOM_AFTER = 1.12

export const spanOf = (runs: readonly Run[]) => Math.max(MS_PER_SECOND, ...runs.map(({ lasts_ms }) => lasts_ms * ROOM_AFTER))

export function ticksOf(span_ms: number): number[] {
  const every = (TICKS_S.find((seconds) => span_ms / (seconds * MS_PER_SECOND) <= MOST_TICKS) ?? TICKS_S[TICKS_S.length - 1]) * MS_PER_SECOND
  return Array.from({ length: Math.floor(span_ms / every) + 1 }, (_, at) => at * every)
}

export interface Lamps {
  isRead: boolean
  isLit: (target: KeyTarget) => boolean | null
  isRoomLit: (id: number) => boolean | null
  rooms: readonly Room[]
}

const isBare = (step: Step, rooms: readonly Room[]) => roomOf(step, rooms)?.rows.length === 0
const lights = ({ on }: Step) => on.kind !== 'leave_alone'
const putsOut = ({ off }: Step) => off.kind !== 'leave_alone'
const litNow = (steps: readonly Step[], { isLit, isRoomLit }: Lamps) => steps.map(({ target }) => (isRoom(target) ? isRoomLit(target.id) : isLit(target)))

export const comesOnBy = (steps: readonly Step[]) => steps.some(lights)

const deciding = (steps: readonly Step[]) => steps.filter(comesOnBy(steps) ? lights : putsOut)

export function isMasterLit(steps: readonly Step[], lamps: Lamps): boolean | null {
  const now = litNow(deciding(steps), lamps)
  if (now.includes(true)) return true
  return !lamps.isRead || (now.length > 0 && now.every((one) => one === null)) ? null : false
}

export function stateSays(steps: readonly Step[], lamps: Lamps): string {
  const isLit = isMasterLit(steps, lamps)
  if (isLit === null) return 'state not heard yet'
  const now = litNow(deciding(steps).filter((step) => !isBare(step, lamps.rooms)), lamps)
  if (now.length === 0) return 'nothing to switch'
  if (!isLit) return 'dark'
  return now.every((one) => one === true) ? 'lit' : 'partly lit'
}

export function turnsNow(steps: readonly Step[], lamps: Lamps): 'on' | 'off' {
  const isLeftToLight = litNow(steps.filter(lights), lamps).some((one) => one !== true)
  const isOneToPutOut = litNow(steps.filter((step) => lights(step) && putsOut(step)), lamps).includes(true)
  return isOneToPutOut || (!isLeftToLight && steps.some(putsOut)) ? 'off' : 'on'
}

interface Known {
  members: ReadonlyMap<number, readonly number[]>
  masters: readonly MasterSwitch[]
  rooms: readonly Room[]
  names: KeyNames
}

export interface Offered {
  target: MasterTarget
  label: string
  why: string | null
}

const lampKey = (id: number) => sourceKey({ scope: 'virtual_lamp', adapter_id: ADAPTER, id })

function keysWithin(target: MasterTarget, { masters, rooms, members }: Known): string[] {
  const steps = stepsOfARow({ target, off: { kind: 'off' }, on: { kind: 'by_the_table' }, pause_ms: 0, missing: false }, 0, masters, null)
  const lights = (place: LightSource) => (isRoom(place) ? (rooms.find(({ id }) => id === place.id)?.rows ?? []).map((row) => row.target) : [place])
  const lampsOf = (light: LightSource) => (light.scope === 'group' ? (members.get(light.id) ?? []).map(lampKey) : [])
  return steps.flatMap(({ target: place }) => [sourceKey(place), ...lights(place).flatMap((light) => [sourceKey(light), ...lampsOf(light)])])
}

export function placesToOffer(draft: MasterDraft, id: number | null, known: Known, lights: readonly OptionGroup<RoomTarget>[]) {
  const { masters, rooms, names } = known
  const here = new Set(draft.rows.map(({ target }) => placeKey(target)))
  const heldBy = (rows: readonly MasterRow[], where: string) =>
    rows.flatMap(({ target }) => keysWithin(target, known).map((key) => [key, `${placeName(target, names)} is in ${where}`] as const))
  const around = masters.filter((one) => one.rows.some(({ target }) => isMaster(target) && target.id === id))
  const beside = around.flatMap((one) => heldBy(one.rows.filter(({ target }) => !isMaster(target) || target.id !== id), one.name))
  const held = new Map([...beside, ...heldBy(draft.rows, 'the list')])
  const holder = masters.find((one) => one.rows.some(({ target }) => isMaster(target) && target.id === id))
  const clash = (target: MasterTarget) => {
    const key = keysWithin(target, known).find((one) => held.has(one))
    return key === undefined ? null : (held.get(key) ?? null)
  }
  const offer = (target: MasterTarget, label: string, why: string | null = null): Offered[] => (here.has(placeKey(target)) ? [] : [{ target, label, why: why ?? clash(target) }])
  const ofAMaster = (one: MasterSwitch) => {
    if (holder) return `${holder.name} holds this one`
    return one.rows.some(({ target }) => isMaster(target)) ? 'holds others itself' : null
  }
  const groups: { label: string; options: Offered[] }[] = [
    { label: 'Rooms', options: rooms.flatMap(({ id: room, name }) => offer({ scope: 'room', id: room }, name)) },
    { label: 'Master switches', options: masters.filter((one) => one.id !== id).flatMap((one) => offer({ scope: 'master_switch', id: one.id }, one.name, ofAMaster(one))) },
    ...lights.map(({ label, options }) => ({ label, options: options.flatMap(({ value, label: name }) => offer(value, name)) })),
  ]
  return groups.filter(({ options }) => options.length > 0)
}

interface Told {
  message?: string
  field?: string
  light?: RoomTarget | null
  master_id?: number | null
  limit?: number
}

export function masterRefusal(body: unknown, draft: MasterDraft | null, names: KeyNames): string | null {
  const told = (body ?? {}) as Told
  const row = rowOfField(told.field, draft?.rows)
  const place = row ? placeName(row.target, names) : 'a row'
  const other = told.master_id == null ? 'another master switch' : masterCalled(told.master_id, names)
  switch (told.message) {
    case 'master_stale_revision':
      return 'it was changed on another screen meanwhile.'
    case 'master_name_taken':
      return 'there is a master switch with this name.'
    case 'masters_limit_reached':
      return `${told.limit} master switches is all the controller keeps. Delete one first.`
    case 'master_rows_limit_reached':
      return `${told.limit} rows in all master switches together is all the controller keeps.`
    case 'master_row_unknown':
      return `there is no ${place} any more. Take it out of the list.`
    case 'master_light_twice': {
      const light = told.light ? sourceName(told.light, names) : place
      const where = told.master_id == null ? 'in this list' : `in ${other}, which holds this list`
      return `with ${place}, ${light} would stand twice ${where}. A light stands in a list once.`
    }
    case 'master_holds_masters':
      return `${place} holds other master switches itself, so it cannot stand in this one.`
    case 'master_is_a_part':
      return `${other} holds this one, so it cannot hold ${place}.`
    case 'master_is_held':
      return `it stands in ${other}. Take it out of there first.`
    default:
      return null
  }
}

export interface MasterPage {
  held: readonly MasterRow[] | null
  edited: readonly MasterRow[] | null
  isLocked: boolean
  problem: NameProblem | null
}

export function masterDoors({ held, edited, isLocked, problem }: MasterPage): SaveDoors {
  const isEmptied = edited?.length === 0 && held?.length !== 0
  const { closed } = doorsOf(edited !== null, isLocked || problem !== null || isEmptied)
  return { unsaved: held === null || edited !== null, closed }
}
