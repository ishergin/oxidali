import type { ButtonDeed, ButtonPortMode, ButtonStep, InputInstance, KeyAction, KeyMaster, KeyRoom, KeyRow, KeyStep, KeyTarget, RoomVerb, RuntimeState } from '../api/types.js'
import { type Dims, LIT_AT, ONE_WAY_TEXT, lampsOf, oneWayOf } from './key-dims.js'

export type KeyKind = KeyAction['kind']
export type Gesture = readonly [gesture: string, label: string, shape: readonly ('tap' | 'long')[]]

const PUSH_BUTTON = 1
const ABSOLUTE_INPUT = 2
const ENTIRE_PERCENT = 100
const FULL_LEVEL = 254
const SECONDS_PER_MINUTE = 60

const GESTURES: readonly Gesture[] = [
  ['short_press', 'press', ['tap']],
  ['double_press', 'press twice', ['tap', 'tap']],
  ['long_press_start', 'hold', ['long']],
]

const TURN: Gesture = ['turn', 'turn', []]
const PUSH_AND_TURN: Gesture = ['push_and_turn', 'push and turn', []]

export const isTurn = (gesture: string) => gesture === TURN[0] || gesture === PUSH_AND_TURN[0]

const RARE_GESTURES: Record<string, string> = {
  press: 'pressed',
  release: 'released',
  long_press_repeat: 'every repeat of a hold',
  long_press_stop: 'end of a hold',
  button_stuck: 'stuck',
  button_free: 'free again',
}

export const gestureOf = (gesture: string): Gesture =>
  [...GESTURES, TURN, PUSH_AND_TURN].find(([known]) => known === gesture) ?? [gesture, RARE_GESTURES[gesture] ?? gesture, ['tap']]

export interface KeyNames {
  lamps: ReadonlyMap<number, string>
  shorts: ReadonlyMap<number, string>
  groups: ReadonlyMap<number, string>
  scenes: ReadonlyMap<number, string>
  channels: ReadonlyMap<number, string>
  rooms: ReadonlyMap<number, string>
  masters: ReadonlyMap<number, string>
}

export interface KeyCell {
  instance: number
  title: string
  gestures: Gesture[]
  knob: boolean
}

const KNOB_KEYS: Record<Exclude<ButtonPortMode, 'four_keys'>, readonly string[]> = {
  encoder_and_two_keys: ['K3', 'K4'],
  encoder_with_push_and_key: ['Push', 'K4'],
}

export function keyTitle(instance: number, mode: ButtonPortMode | null | undefined): string {
  if (mode === undefined || mode === null || mode === 'four_keys') return titleOf(instance, instance, mode)
  return instance === 0 ? 'Knob' : titleOf(instance - 1, instance, mode)
}

export function heardText({ instance, event }: { instance: number; event: string }, mode: ButtonPortMode | null | undefined): string {
  return `${keyTitle(instance, mode)} ${event.replaceAll('_', ' ')}`
}

function titleOf(index: number, instance: number, mode: ButtonPortMode | null | undefined): string {
  if (mode === undefined) return `Button ${instance}`
  if (mode === null || mode === 'four_keys') return `K${index + 1}`
  return KNOB_KEYS[mode][index] ?? `K${index + 1}`
}

export function keyCells(
  instances: readonly Pick<InputInstance, 'instance_number' | 'instance_type'>[],
  mode: ButtonPortMode | null | undefined,
  rows: readonly Pick<KeyRow, 'instance' | 'gesture'>[],
): KeyCell[] {
  const keys = instances.filter((instance) => instance.instance_type === PUSH_BUTTON)
  const knobs = instances.filter((instance) => instance.instance_type === ABSOLUTE_INPUT)
  const turns = mode === 'encoder_with_push_and_key' ? [TURN, PUSH_AND_TURN] : [TURN]
  const knobCells = knobs.map(({ instance_number: instance }) => ({
    instance,
    title: knobs.length > 1 ? `Knob ${instance}` : 'Knob',
    gestures: turns,
    knob: true,
  }))
  const keyCells = keys.map(({ instance_number: instance }, index) => {
    const known = GESTURES.map(([gesture]) => gesture)
    const extra = rows.filter((row) => row.instance === instance && !known.includes(row.gesture))
    const rare = extra.map(({ gesture }) => gestureOf(gesture))
    return { instance, title: titleOf(index, instance, mode), gestures: [...GESTURES, ...rare], knob: false }
  })
  return [...knobCells, ...keyCells]
}

export function rowOf(rows: readonly KeyRow[], instance: number, gesture: string): KeyRow | undefined {
  return rows.find((row) => row.instance === instance && row.gesture === gesture)
}

function named(names: ReadonlyMap<number, string>, id: number, kind: string): string {
  return names.get(id) || `${kind} ${id}`
}

export function targetName(target: KeyTarget, names: KeyNames): string {
  switch (target.scope) {
    case 'virtual_lamp':
      return named(names.lamps, target.id, 'lamp')
    case 'group':
      return named(names.groups, target.id, 'group')
    case 'cluster_channel':
      return named(names.channels, target.id, 'channel')
    case 'broadcast':
      return 'all lamps'
  }
}

export const roomCalled = (id: number | null, names: KeyNames) => (id === null ? 'the whole house' : named(names.rooms, id, 'room'))

export const masterCalled = (id: number, names: KeyNames) => named(names.masters, id, 'master switch')

export interface LightNow {
  adapter: number
  power: ReadonlyMap<number, RuntimeState['power']>
  members: ReadonlyMap<number, readonly number[]>
}

export const powerForTheNight = ({ power, error }: Pick<RuntimeState, 'power' | 'error'>): RuntimeState['power'] => (error ? 'off' : power)

function litBy(power: RuntimeState['power'] | undefined): boolean | null {
  return power === 'on' ? true : power === 'off' ? false : null
}

export function isLit(target: KeyTarget, { adapter, power, members }: LightNow): boolean | null {
  if (target.scope === 'cluster_channel' || target.adapter_id !== adapter) return null
  const everyone = [...power.keys()]
  const lamps = target.scope === 'broadcast' ? everyone : target.scope === 'group' ? (members.get(target.id) ?? []) : [target.id]
  return anyLit(lamps.map((lamp) => litBy(power.get(lamp))))
}

export interface Burning {
  power: LightNow['power']
  members: LightNow['members']
  channels: ReadonlyMap<number, boolean | null>
}

export function burns(target: KeyTarget, { power, members, channels }: Burning): boolean | null {
  if (target.scope === 'cluster_channel') return channels.get(target.id) ?? null
  const lamps = target.scope === 'group' ? (members.get(target.id) ?? []) : target.scope === 'virtual_lamp' ? [target.id] : [...power.keys()]
  return anyOf(lamps.map((lamp) => power.has(lamp) && litBy(power.get(lamp))))
}

export function anyOf(lights: readonly (boolean | null)[]): boolean | null {
  if (lights.includes(true)) return true
  return lights.includes(null) ? null : false
}

export function anyLit(lights: readonly (boolean | null)[]): boolean | null {
  if (lights.includes(true)) return true
  return lights.length > 0 && lights.every((lit) => lit === false) ? false : null
}

type PlaceOnTheBus = NonNullable<ButtonStep['target']>

export function placeName(target: PlaceOnTheBus, names: KeyNames): string {
  if (target.scope === 'broadcast') return 'all lamps'
  const id = target.address ?? 0
  return target.scope === 'group' ? named(names.groups, id, 'group') : named(names.shorts, id, 'SA')
}

export const levelText = (level: number) => `${Math.round((level * ENTIRE_PERCENT) / FULL_LEVEL)} %`

export const sceneName = (scene: number, names: KeyNames) => {
  const name = names.scenes.get(scene)
  return name ? `Scene «${name}»` : `Scene ${scene}`
}

function atLevel(level: number | null): string {
  return level === null ? '' : `, ${levelText(level)}`
}

export function timeText(seconds: number): string {
  return seconds % SECONDS_PER_MINUTE === 0 ? `${seconds / SECONDS_PER_MINUTE} min` : `${seconds} s`
}

const TURN_TEXT = { turn_brightness: 'Brightness', turn_temperature: 'Colour temperature', turn_colour: 'Colour' }

const countText = (count: number) => `${count} ${count === 1 ? 'command' : 'commands'}`

export function actionText(action: KeyAction, names: KeyNames): string {
  switch (action.kind) {
    case 'toggle':
      return action.level === null ? 'On / off' : `On at ${levelText(action.level)} / off`
    case 'on':
      return `On at ${levelText(action.level)}`
    case 'off':
      return 'Off'
    case 'dim':
      return 'Dim, other way each time'
    case 'scene':
      return sceneName(action.scene, names)
    case 'temperature':
      return `${action.kelvin} K${atLevel(action.level)}`
    case 'colour':
      return `Colour${atLevel(action.level)}`
    case 'on_then_off':
      return `On for ${timeText(action.seconds)}`
    case 'night':
      return 'On / off, dim at night'
    case 'next_scene':
      return 'Next scene'
    case 'all_off':
      return 'All off, leaving home'
    case 'commands': {
      const held = oneWayOf(action)
      return held ? ONE_WAY_TEXT[held.way] : countText(action.lit.length + action.dark.length)
    }
    case 'turn_brightness':
    case 'turn_temperature':
    case 'turn_colour':
      return TURN_TEXT[action.kind]
  }
}

export const ROOM_TEXT: Readonly<Record<RoomVerb, string>> = {
  toggle: 'Room light',
  on: 'Room light, only on',
  off: 'Room light, only off',
  usual_on: 'Room light, usual even at night',
  dim: 'Dim, other way each time',
  ...ONE_WAY_TEXT,
  good_night: 'Good night',
  good_morning: 'Good morning',
}

const MASTER_TEXT: Readonly<Partial<Record<RoomVerb, string>>> = {
  toggle: 'Master switch',
  on: 'Master switch, only on',
  off: 'Master switch, only off',
}

export const masterText = (verb: RoomVerb) => MASTER_TEXT[verb] ?? ROOM_TEXT[verb]

type Leads = Pick<KeyRow, 'room' | 'master'>
type Work = Leads & Pick<KeyRow, 'action'>

const leads = ({ room, master }: Leads): KeyRoom | KeyMaster | null => room ?? master ?? null

export const hasWork = (work: Work) => work.action !== null || leads(work) !== null

export function workText({ action, room, master }: Work, names: KeyNames): string {
  if (room) return ROOM_TEXT[room.verb]
  if (master) return masterText(master.verb)
  return action ? actionText(action, names) : ''
}

function workNames({ action, room, master }: Work, names: KeyNames): string[] {
  if (room) return [roomCalled(room.room_id, names)]
  if (master) return [masterCalled(master.master_id, names)]
  return action && action.kind !== 'all_off' ? targetsText(action, names) : []
}

export function workSentence(work: Work, names: KeyNames): string {
  return [workText(work, names), ...workNames(work, names)].join(', ')
}

const once = (names: string[]) => names.filter((name, index) => names.indexOf(name) === index)

export function targetsText(action: KeyAction, names: KeyNames): string[] {
  if (action.kind === 'all_off') return ['all lamps']
  if (action.kind !== 'commands') return action.targets.map((target) => targetName(target, names))
  const steps: KeyStep[] = [...action.lit, ...action.dark]
  return once(steps.flatMap((step) => (step.target ? [targetName(step.target, names)] : [])))
}

export interface SimpleDeed {
  kind: 'toggle' | 'on' | 'off' | 'scene' | Dims | 'temperature' | 'colour'
  targets: PlaceOnTheBus[]
  ask: PlaceOnTheBus | null
  level: number | null
  scene: number
  mirek: number
  rgb: [number, number, number]
}

export const DEFAULT_MIREK = 333
export const WHITE: [number, number, number] = [254, 254, 254]
const MIREK_PER_KELVIN = 1_000_000

const KELVIN_GRAIN = 50

export const mirekOf = (kelvin: number) => Math.round(MIREK_PER_KELVIN / kelvin)
export const kelvinOf = (mirek: number) => Math.round(MIREK_PER_KELVIN / mirek / KELVIN_GRAIN) * KELVIN_GRAIN

const same = (one: unknown, other: unknown) => JSON.stringify(one) === JSON.stringify(other)
const everyIs = (steps: readonly ButtonStep[], command: string) =>
  steps.length > 0 && steps.every((step) => step.command === command)
const placesOf = (steps: readonly ButtonStep[]) => steps.flatMap((step) => (step.target ? [step.target] : []))

export function deedOf({ kind, targets, ask, level, scene, mirek, rgb }: SimpleDeed): ButtonDeed {
  const each = (...steps: Omit<ButtonStep, 'target'>[]): ButtonStep[] =>
    targets.flatMap((target) => steps.map((step) => ({ ...step, target }) as ButtonStep))
  const lit = level === null ? [] : [{ command: 'level', level }]
  const on = level === null ? each({ command: 'last_active' }) : each({ command: 'level', level })
  const always = { repeats: false, condition: { kind: 'always' } as const, dark: [] }
  const asked = ask === null ? ({ kind: 'remembered' } as const) : ({ kind: 'lamp', target: ask } as const)
  switch (kind) {
    case 'toggle':
      return { repeats: false, condition: asked, lit: each({ command: 'off' }), dark: on }
    case 'on':
      return { ...always, lit: on }
    case 'off':
      return { ...always, lit: each({ command: 'off' }) }
    case 'scene':
      return { ...always, lit: each({ command: 'scene', scene }) }
    case 'temperature':
      return { ...always, lit: each({ command: 'temperature', mirek }, ...lit) }
    case 'colour':
      return { ...always, lit: each({ command: 'colour', rgb }, ...lit) }
    case 'dim': {
      const steps = each({ command: 'dim_alternate' })
      return { repeats: true, condition: asked, lit: steps, dark: steps }
    }
    case 'dim_up':
      return { repeats: true, condition: asked, lit: each({ command: LIT_AT[kind] }), dark: each({ command: 'on_and_step_up' }) }
    case 'dim_down':
      return { ...always, repeats: true, lit: each({ command: LIT_AT[kind] }) }
  }
}

function guessed(deed: ButtonDeed): SimpleDeed | null {
  const { condition, lit, dark } = deed
  const first = lit[0]
  if (!first) return null
  const { level = null, scene = 0, mirek = DEFAULT_MIREK, rgb = WHITE } = { ...lit[1], ...first } as Partial<ButtonStep>
  const plain = { targets: lampsOf(lit), ask: null, level: null, scene, mirek, rgb }
  if (condition.kind !== 'always') {
    const ask = condition.kind === 'lamp' ? condition.target : null
    const kind = everyIs(lit, 'dim_alternate') ? 'dim' : everyIs(lit, LIT_AT.dim_up) ? 'dim_up' : 'toggle'
    return { ...plain, kind, ask, level: dark[0]?.level ?? null }
  }
  if (everyIs(lit, 'off')) return { ...plain, kind: 'off' }
  if (everyIs(lit, LIT_AT.dim_down)) return { ...plain, kind: 'dim_down' }
  if (everyIs(lit, 'scene')) return { ...plain, kind: 'scene' }
  if (first.command === 'temperature' || first.command === 'colour') return { ...plain, kind: first.command, level }
  const switchesOn = everyIs(lit, 'level') || everyIs(lit, 'last_active')
  return switchesOn ? { ...plain, kind: 'on', level: first.level ?? null } : null
}

const alike = (steps: readonly ButtonStep[]) => steps.map(({ command, target, level, scene, mirek, rgb }) => [command, target, level, scene, mirek, rgb])

export function simpleOf(deed: ButtonDeed): SimpleDeed | null {
  const simple = guessed(deed)
  if (simple === null) return null
  const again = deedOf(simple)
  const whole = same(alike(again.lit), alike(deed.lit)) && same(alike(again.dark), alike(deed.dark))
  return whole && again.repeats === deed.repeats ? simple : null
}

export type TurnKind = 'turn_brightness' | 'turn_temperature' | 'turn_colour'

export interface TurnDeed {
  kind: TurnKind
  targets: PlaceOnTheBus[]
  warms: boolean
}

const MOST_STEPS = 8
const STEPS_PER_DETENT = 4

export function turnDeed({ kind, targets, warms }: TurnDeed): ButtonDeed {
  const half = (command: string, times = 1): ButtonDeed => ({
    repeats: false,
    condition: { kind: 'always' },
    lit: targets.flatMap((target) => Array.from({ length: times }, () => ({ command, target }))),
    dark: [],
  })
  if (kind === 'turn_brightness') {
    const asked: ButtonDeed = { ...half('up'), condition: { kind: 'lamp', target: targets[0] }, dark: half('on_and_step_up').lit }
    return { ...asked, back: half('down') }
  }
  if (kind === 'turn_colour') return { ...half('hue_forward'), back: half('hue_back') }
  const times = Math.min(Math.max(Math.floor(MOST_STEPS / targets.length), 1), STEPS_PER_DETENT)
  const [cooler, warmer] = [half('cooler', times), half('warmer', times)]
  return warms ? { ...warmer, back: cooler } : { ...cooler, back: warmer }
}

const TURN_STARTS: Record<string, TurnKind> = { up: 'turn_brightness', cooler: 'turn_temperature', warmer: 'turn_temperature', hue_forward: 'turn_colour' }

export function turnOf(deed: ButtonDeed): TurnDeed | null {
  const command = deed.lit[0]?.command ?? ''
  const kind = TURN_STARTS[command]
  const targets = lampsOf(deed.lit)
  if (kind === undefined || targets.length === 0) return null
  const turn = { kind, targets, warms: command === 'warmer' }
  return same(halves(turnDeed(turn)), halves(deed)) ? turn : null
}

const halves = (deed: ButtonDeed) =>
  [deed, deed.back].map((half) => half && [half.repeats, half.condition, alike(half.lit), alike(half.dark)])

const stepsOf = (deed: ButtonDeed): ButtonStep[] => [...deed.lit, ...deed.dark, ...(deed.back ? stepsOf(deed.back) : [])]

export function deedText(deed: ButtonDeed | null, names: KeyNames): string {
  if (deed === null || stepsOf(deed).every(({ command }) => command === 'pause')) return 'Nothing'
  if (deed.back) {
    const turn = turnOf(deed)
    return turn ? TURN_TEXT[turn.kind] : countText(stepsOf(deed).length)
  }
  const simple = simpleOf(deed)
  switch (simple?.kind) {
    case undefined:
      return countText(deed.lit.length + deed.dark.length)
    case 'toggle':
      return simple.level === null ? 'On / off' : `On at ${levelText(simple.level)} / off`
    case 'on':
      return simple.level === null ? 'On' : `On at ${levelText(simple.level)}`
    case 'off':
      return 'Off'
    case 'scene':
      return sceneName(simple.scene, names)
    case 'temperature':
      return `${kelvinOf(simple.mirek)} K${atLevel(simple.level)}`
    case 'colour':
      return `Colour${atLevel(simple.level)}`
    case 'dim':
    case 'dim_up':
    case 'dim_down':
      return ROOM_TEXT[simple.kind]
  }
}

export function standInText(row: KeyRow, names: KeyNames): string {
  const { without_controller: alone } = row
  const deed = alone?.action ?? null
  const led = leads(row)
  const follows = alone?.same === true && deed !== null && led !== null && led.verb !== 'good_morning'
  return follows && simpleOf(deed) === null ? workText(row, names) : deedText(deed, names)
}

export function deedTargets(deed: ButtonDeed | null, names: KeyNames): string[] {
  if (deed === null) return []
  return once(placesOf(stepsOf(deed)).map((place) => placeName(place, names)))
}

export interface KeyDraft {
  action: KeyAction | null
  room: KeyRoom | null
  master: KeyMaster | null
  same: boolean
  deed: ButtonDeed | null
}

export const FOLLOWS_ONCE_SAVED = 'The same, once it is saved'

export const rulesText = (rules: readonly string[]) => rules.map((rule) => `«${rule}»`).join(', ')

export function followsOnceSaved(draft: KeyDraft, row: KeyRow | undefined): boolean {
  const led = leads(draft)
  const stands = same(led, row ? leads(row) : null) && (led !== null || same(draft.action, row?.action ?? null))
  return draft.same && hasWork(draft) && !(stands && row?.without_controller?.same !== false)
}

const THE_SAME = 'The same'
const THE_SAME_FOR_A_ROOM: Record<RoomVerb, string> = {
  toggle: 'The same, usual light, in one step',
  on: 'The same, usual light, in one step',
  usual_on: 'The same, usual light, in one step',
  off: 'The same, in one step',
  dim: THE_SAME,
  dim_up: 'The same, usual light',
  dim_down: THE_SAME,
  good_night: 'Off, the night does not begin',
  good_morning: 'Nothing',
}

function sameForWhatItLeads(led: KeyRoom | KeyMaster): string {
  const isOfTheHouse = 'room_id' in led && led.room_id === null
  return led.verb === 'good_night' && isOfTheHouse ? 'Off, all lamps' : THE_SAME_FOR_A_ROOM[led.verb]
}

export function aloneText(draft: KeyDraft, row: KeyRow | undefined, names: KeyNames): string {
  if (followsOnceSaved(draft, row)) return FOLLOWS_ONCE_SAVED
  const led = leads(draft)
  const whole = led !== null || !row?.without_controller?.simpler
  if (draft.same && hasWork(draft) && draft.deed !== null && whole) return led === null ? THE_SAME : sameForWhatItLeads(led)
  const deed = draft.same && !hasWork(draft) ? null : draft.deed
  const instead = !hasWork(draft) && row?.rules.length ? `, instead of ${rulesText(row.rules)}` : ''
  return `${deedText(deed, names)}${instead}`
}

export function aloneSentence(draft: KeyDraft, row: KeyRow | undefined, names: KeyNames): string {
  if (draft.deed === null || followsOnceSaved(draft, row)) return aloneText(draft, row, names)
  return [deedText(draft.deed, names), ...deedTargets(draft.deed, names)].join(', ')
}

export function onlyAlone(row: KeyRow): boolean {
  return !hasWork(row) && row.rules.length === 0 && (row.without_controller?.action ?? null) !== null
}

export function linePlight(row: KeyRow, alone: boolean): string[] {
  const { rules, events_ready: ready, without_controller: button } = row
  const starts = hasWork(row) || rules.length > 0
  const said = [
    !alone && hasWork(row) && rules.length > 0 ? 'both run' : null,
    !alone && starts && !ready ? 'events are not set up' : null,
    button?.outdated ? 'the button holds an older version' : null,
    button?.unknown_lamp ? 'names a lamp this controller does not know' : null,
  ]
  return said.filter((one) => one !== null)
}

const doesLess = (row: KeyRow) =>
  (hasWork(row) || row.rules.length > 0) && (!row.without_controller?.action || row.without_controller.simpler)

export function keysDoingLess(rows: readonly KeyRow[], cells: readonly KeyCell[]): string[] {
  return cells.flatMap(({ instance, title, gestures }) =>
    gestures.flatMap(([gesture, label]) => {
      const row = rowOf(rows, instance, gesture)
      return row && doesLess(row) ? [`${title} ${label}`] : []
    }),
  )
}

export function ownRows(rows: readonly KeyRow[]): KeyRow[] {
  return rows.flatMap((row) => {
    const alone = row.without_controller
    if (!alone?.action) return []
    const own = { ...alone, same: false, simpler: false, outdated: false }
    return [{ ...row, action: null, room: null, master: null, rules: [], events_ready: true, without_controller: own }]
  })
}

export function isLastCommand(commands: number, row: KeyRow | undefined): boolean {
  return commands === 1 && (row?.without_controller?.action ?? null) !== null
}

const acts = (count: number, verb: string) => `${count} ${count === 1 ? 'action' : 'actions'} ${verb}`

export const MAY_NOT_ACT = 'This button may not act itself: without the controller its keys do nothing.'

export function aloneSummary(rows: readonly KeyRow[]): { text: string; warns: boolean } {
  const held = rows.filter((row) => hasWork(row) || row.rules.length > 0)
  const silent = held.filter((row) => row.without_controller?.action === null).length
  const simpler = held.filter((row) => row.without_controller?.simpler).length
  const outdated = held.filter((row) => row.without_controller?.outdated).length
  const own = rows.filter(onlyAlone).length
  if (held.length + own === 0) return { text: 'No key has an action yet.', warns: false }
  if (silent + simpler + outdated + own === 0) return { text: 'Without the controller every key works the same.', warns: false }
  const parts = [
    silent > 0 ? acts(silent, silent === 1 ? 'does nothing' : 'do nothing') : null,
    simpler > 0 ? acts(simpler, simpler === 1 ? 'does something simpler' : 'do something simpler') : null,
    outdated > 0 ? acts(outdated, outdated === 1 ? 'is an older version' : 'are older versions') : null,
    own > 0 ? acts(own, own === 1 ? 'runs that the controller does not have' : 'run that the controller does not have') : null,
  ]
  return { text: `Without the controller ${parts.filter((part) => part !== null).join(', ')}.`, warns: true }
}
