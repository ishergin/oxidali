import type { ButtonDeed, ButtonStep, KeyAction, KeyMaster, KeyRoom, KeyRow, KeySaveBody, KeyStep, KeyTarget, RoomVerb } from '../api/types.js'
import { ADAPTER } from '../format.js'
import { RAW_CHOICES, frameProblem, isRaw } from './key-frames.js'
import { type Dims, ONE_WAY_TEXT, type OneWay, dimsTheRoom, lampsOf, oneWayAction, oneWayOf } from './key-dims.js'
import { DEFAULT_MIREK, type KeyDraft, type KeyKind, ROOM_TEXT, type SimpleDeed, type TurnKind, WHITE, deedOf, hasWork, isTurn, simpleOf, turnDeed, turnOf } from './key-view.js'

export type { KeyDraft }

export const MAX_TARGETS = 8
export const MAX_STEPS = 8
export const MAX_PAUSE_MS = 60_000
export const KELVIN = { min: 1000, max: 10_000 }

const DEFAULT_LEVEL = 200
const NIGHT_LEVEL = 10
const DEFAULT_KELVIN = 3000
const WARMEST_KELVIN = 2700
const COOLEST_KELVIN = 6500
const DEFAULT_SECONDS = 120
const DEFAULT_PAUSE_MS = 500
export const HOLD = 'long_press_start'
export const EVERYTHING: KeyTarget = { scope: 'broadcast', adapter_id: ADAPTER }

export type Choice = KeyKind | OneWay | 'none'

type Offered = readonly (readonly [Exclude<Choice, 'none'>, string])[]

export const ACTION_CHOICES: Offered = [
  ['toggle', 'On / off'],
  ['on', 'On at a level'],
  ['off', 'Off'],
  ['scene', 'Scene'],
  ['temperature', 'Colour temperature'],
  ['colour', 'Colour'],
  ['dim_up', ONE_WAY_TEXT.dim_up],
  ['dim_down', ONE_WAY_TEXT.dim_down],
  ['dim', 'Dim, other way each time'],
  ['commands', 'Commands…'],
  ['on_then_off', 'On, then off by itself'],
  ['night', 'On / off, dim at night'],
  ['next_scene', 'Next scene'],
  ['all_off', 'All off, leaving home'],
]

export const TURN_CHOICES: readonly (readonly [TurnKind, string])[] = [
  ['turn_brightness', 'Brightness'],
  ['turn_temperature', 'Colour temperature'],
  ['turn_colour', 'Colour'],
]

const isForAHold = (kind: string) => kind === 'dim' || kind === 'dim_up' || kind === 'dim_down'

export function choicesFor(gesture: string, held: readonly Choice[] = []): Offered {
  if (isTurn(gesture)) return TURN_CHOICES
  const isOffered = (kind: Choice) => (kind === 'night' ? held.includes(kind) : !isForAHold(kind) || gesture === HOLD)
  return ACTION_CHOICES.filter(([kind]) => isOffered(kind))
}

export function choiceOf(action: KeyAction | null): Choice {
  return oneWayOf(action)?.way ?? action?.kind ?? 'none'
}

export type NightVerb = Extract<RoomVerb, 'good_night' | 'good_morning'>

const ROOM_DIMS = { room_dim_up: 'dim_up', room_dim_down: 'dim_down', room_dim: 'dim' } as const

type RoomDim = keyof typeof ROOM_DIMS

export type RoomChoice = 'room' | RoomDim | NightVerb

const dimOf = (choice: RoomChoice): Dims | null => (choice in ROOM_DIMS ? ROOM_DIMS[choice as RoomDim] : null)

const NIGHT_VERBS: readonly NightVerb[] = ['good_night', 'good_morning']

export function roomChoicesFor(gesture: string, isThereARoom: boolean): readonly (readonly [RoomChoice, string])[] {
  if (isTurn(gesture)) return []
  const nights = NIGHT_VERBS.map((verb) => [verb, ROOM_TEXT[verb]] as const)
  if (!isThereARoom) return nights
  const light = ['room', ROOM_TEXT.toggle] as const
  const dims = gesture === HOLD ? Object.entries(ROOM_DIMS).map(([choice, verb]) => [choice as RoomDim, ROOM_TEXT[verb]] as const) : []
  return [light, ...dims, ...nights]
}

export const turnsTheNight = (verb: RoomVerb): verb is NightVerb => NIGHT_VERBS.includes(verb as NightVerb)

export function roomChoice({ verb }: KeyRoom): RoomChoice {
  if (turnsTheNight(verb)) return verb
  return dimsTheRoom(verb) ? `room_${verb}` : 'room'
}

export function verbFor(choice: RoomChoice, before: RoomVerb | undefined): RoomVerb {
  const dim = dimOf(choice)
  if (dim !== null) return dim
  if (turnsTheNight(choice as RoomVerb)) return choice as NightVerb
  return before === undefined || dimsTheRoom(before) || turnsTheNight(before) ? 'toggle' : before
}

export function roomFor(choice: RoomChoice, before: KeyRoom | null, first: number): KeyRoom {
  const verb = verbFor(choice, before?.verb)
  if (turnsTheNight(verb)) return { room_id: before !== null && turnsTheNight(before.verb) ? before.room_id : null, verb }
  return { room_id: before?.room_id ?? first, verb }
}

export type Way = Exclude<RoomVerb, 'usual_on' | Dims | NightVerb>

export const WAYS: readonly (readonly [Way, string])[] = [
  ['toggle', 'off if lit, on if dark'],
  ['on', 'only on'],
  ['off', 'only off'],
]

export function wayOf(verb: RoomVerb): Way {
  if (turnsTheNight(verb)) return 'toggle'
  return verb === 'usual_on' || dimsTheRoom(verb) ? 'on' : verb
}

const scenic = (target: KeyTarget) => target.scope !== 'cluster_channel'
const targetsOf = (action: KeyAction | null): KeyTarget[] => {
  if (action?.kind === 'commands') return lampsOf([...action.lit, ...action.dark]).slice(0, MAX_TARGETS)
  return action && 'targets' in action ? action.targets : []
}
const recalls = (kind: Choice | undefined) => kind === 'scene' || kind === 'next_scene'

function keptTargets(kind: Choice, before: KeyAction | null): KeyTarget[] {
  const targets = targetsOf(before)
  if (recalls(kind)) return targets.filter(scenic)
  return recalls(before?.kind) ? targets.filter((target) => target.scope !== 'broadcast') : targets
}

const levelOf = (action: KeyAction | null): number | null => (action && 'level' in action ? action.level : null)

export function actionOf(kind: Choice, before: KeyAction | null): KeyAction | null {
  const targets = keptTargets(kind, before)
  const level = levelOf(before)
  switch (kind) {
    case 'none':
      return null
    case 'toggle':
      return { kind, targets, level }
    case 'on':
      return { kind, targets, level: level ?? DEFAULT_LEVEL }
    case 'off':
    case 'dim':
      return { kind, targets }
    case 'dim_up':
    case 'dim_down':
      return oneWayAction(kind, targets)
    case 'scene':
      return { kind, targets: targetsOf(before).length === 0 ? [EVERYTHING] : targets, scene: 0 }
    case 'temperature':
      return { kind, targets, kelvin: DEFAULT_KELVIN, level }
    case 'colour':
      return { kind, targets, rgb: WHITE, level }
    case 'on_then_off':
      return { kind, targets, level, seconds: DEFAULT_SECONDS }
    case 'night':
      return { kind, targets, level: level ?? DEFAULT_LEVEL, night_level: NIGHT_LEVEL, from: '23:00', to: '07:00' }
    case 'next_scene':
      return { kind, targets: targets.slice(0, 1), scenes: [0, 1] }
    case 'all_off':
      return { kind }
    case 'commands':
      return before?.kind === kind ? before : { kind, depends_on: null, lit: [newStep(targets[0])], dark: [], repeats: false }
    case 'turn_brightness':
    case 'turn_colour':
      return { kind, targets }
    case 'turn_temperature':
      return { kind, targets, from_kelvin: WARMEST_KELVIN, to_kelvin: COOLEST_KELVIN }
  }
}

export function newStep(target: KeyTarget | undefined): KeyStep {
  return { command: 'level', target, level: DEFAULT_LEVEL }
}

const OPERANDS: Record<string, Partial<KeyStep> & Partial<ButtonStep>> = {
  level: { level: DEFAULT_LEVEL },
  scene: { scene: 0 },
  temperature: { kelvin: DEFAULT_KELVIN },
  colour: { rgb: WHITE },
}

export const STEP_CHOICES: readonly (readonly [string, readonly (readonly [string, string])[]])[] = [
  ['Light', [['level', 'Level'], ['off', 'Off'], ['last_active', 'Last active level'], ['max', 'Maximum'], ['min', 'Minimum']]],
  ['Brightness', [
    ['step_up', 'Step up'], ['step_down', 'Step down'], ['on_and_step_up', 'On and step up'],
    ['step_down_and_off', 'Step down and off'], ['up', 'Up'], ['down', 'Down'], ['stop_fading', 'Stop fading'],
  ]],
  ['Colour and scenes', [['scene', 'Scene'], ['temperature', 'Colour temperature'], ['colour', 'Colour']]],
  ['Time', [['pause', 'Pause']]],
]

export const OWN_STEP_CHOICES = [...STEP_CHOICES, RAW_CHOICES]

export function withCommand<T extends KeyStep | ButtonStep>(step: T, command: string, target: KeyStep['target'] | ButtonStep['target']): T {
  if (command === 'pause') return { command, pause_ms: DEFAULT_PAUSE_MS } as T
  if (isRaw(command)) return { command, frame: '', twice: false } as T
  return { command, target: step.target ?? target, ...OPERANDS[command] } as T
}

export function ownProblem(deed: ButtonDeed | null, last: boolean): string | null {
  return last && deed === null ? 'The button needs at least one command.' : deedProblem(deed)
}

const missing = (steps: readonly { command: string; target?: unknown }[]) =>
  steps.some((step) => step.command !== 'pause' && step.target === undefined)

const pausesProblem = (steps: readonly { command: string }[]) =>
  steps.some((step) => step.command === 'pause') ? 'A repeated list has no pauses.' : null

function commandsProblem(action: Extract<KeyAction, { kind: 'commands' }>): string | null {
  const branches = action.depends_on === null ? [action.lit] : [action.lit, action.dark]
  if (branches.every((steps) => steps.length === 0)) return 'Add a command.'
  if (branches.some(missing)) return 'Pick a lamp for every command.'
  return action.repeats ? pausesProblem(branches.flat()) : null
}

export function problemOf(action: KeyAction | null): string | null {
  if (action === null || action.kind === 'all_off') return null
  if (oneWayOf(action)?.targets.length === 0) return 'Pick a lamp.'
  if (action.kind === 'commands') return commandsProblem(action)
  if (action.kind === 'next_scene') return action.scenes.length < 2 ? 'Pick at least two scenes.' : null
  if (action.targets.length === 0) return 'Pick a lamp.'
  if (action.kind === 'turn_temperature' && action.from_kelvin === action.to_kelvin) return 'The two ends need to differ.'
  return action.kind === 'night' && action.from === action.to ? 'The night needs a start and an end.' : null
}

export function deedProblem(deed: ButtonDeed | null): string | null {
  if (deed === null) return null
  if (deed.back) return deedProblem({ ...deed, back: undefined }) ?? deedProblem(deed.back)
  const steps = [...deed.lit, ...deed.dark]
  if (steps.length === 0) return 'Pick a lamp.'
  if (deed.lit.length > MAX_STEPS || deed.dark.length > MAX_STEPS) return 'The button holds eight commands: fewer lamps, or the last level.'
  const [frames, commands] = [steps.filter((step) => isRaw(step.command)), steps.filter((step) => !isRaw(step.command))]
  if (missing(commands)) return 'Pick a lamp for every command.'
  return frames.map(frameProblem).find((problem) => problem !== null) ?? (deed.repeats ? pausesProblem(steps) : null)
}

export type DeedChoice = SimpleDeed['kind'] | 'commands' | 'none'

export const DEED_CHOICES: readonly (readonly [DeedChoice, string])[] = [
  ['none', 'Nothing'],
  ['toggle', 'On / off'],
  ['on', 'On'],
  ['off', 'Off'],
  ['scene', 'Scene'],
  ['temperature', 'Colour temperature'],
  ['colour', 'Colour'],
  ['dim_up', ONE_WAY_TEXT.dim_up],
  ['dim_down', ONE_WAY_TEXT.dim_down],
  ['dim', 'Dim, other way each time'],
  ['commands', 'Commands…'],
]

export function deedChoice(deed: ButtonDeed | null): DeedChoice {
  return deed === null ? 'none' : (simpleOf(deed)?.kind ?? 'commands')
}

export function deedChoicesFor(gesture: string): readonly (readonly [DeedChoice, string])[] {
  return DEED_CHOICES.filter(([kind]) => !isForAHold(kind) || gesture === HOLD)
}

export type TurnChoice = TurnKind | 'none' | 'own'

export function turnChoice(deed: ButtonDeed | null): TurnChoice {
  return deed === null ? 'none' : (turnOf(deed)?.kind ?? 'own')
}

export function turnFor(choice: TurnChoice, before: ButtonDeed | null): ButtonDeed | null {
  if (choice === 'none') return null
  if (choice === 'own') return before
  const held = before === null ? null : turnOf(before)
  return turnDeed({ kind: choice, targets: held?.targets ?? [EVERY_LAMP], warms: held?.warms ?? false })
}

const EVERY_LAMP = { scope: 'broadcast' } as const

export function deedFor(choice: DeedChoice, before: ButtonDeed | null): ButtonDeed | null {
  if (choice === 'none') return null
  const held = before === null ? null : simpleOf(before)
  if (choice === 'commands') {
    if (before?.lit.length || before?.dark.length) return before
    const first = { command: 'level', target: EVERY_LAMP, level: DEFAULT_LEVEL }
    return { repeats: false, condition: { kind: 'always' }, lit: [first], dark: [] }
  }
  const named = before === null ? [] : lampsOf([...before.lit, ...before.dark]).slice(0, MAX_TARGETS)
  const targets = named.length > 0 ? named : [EVERY_LAMP]
  const { level = null, scene = 0, mirek = DEFAULT_MIREK, rgb = WHITE } = held ?? {}
  return deedOf({ kind: choice, targets, ask: targets[0], level, scene, mirek, rgb })
}

export function masterFor(before: Pick<KeyDraft, 'room' | 'master'>, first: number): KeyMaster {
  return { master_id: before.master?.master_id ?? first, verb: before.master?.verb ?? verbFor('room', before.room ? wayOf(before.room.verb) : undefined) }
}

export function draftProblem(draft: KeyDraft): string | null {
  return draft.room === null && draft.master === null ? problemOf(draft.action) : null
}

export function draftOf(row: KeyRow | undefined): KeyDraft {
  const alone = row?.without_controller ?? null
  return { action: row?.action ?? null, room: row?.room ?? null, master: row?.master ?? null, same: alone?.same ?? true, deed: alone?.action ?? null }
}

export function isUnsaved(draft: KeyDraft, row: KeyRow | undefined): boolean {
  const held = draftOf(row)
  const nothing = (one: KeyDraft) => !hasWork(one) && one.deed === null
  const alone = (one: KeyDraft) => (one.same || nothing(one) ? null : { deed: one.deed })
  const told = (one: KeyDraft) => JSON.stringify([one.room ?? one.master ?? one.action, alone(one)])
  return told(draft) !== told(held)
}

export function owed(row: KeyRow | undefined): string | null {
  if (row === undefined) return null
  if (row.action !== null && !row.events_ready) return 'Events are not set up. Save again.'
  return row.without_controller?.outdated ? 'The button holds an older version. Save again.' : null
}

export function drafted(rows: readonly KeyRow[], place: { instance: number; gesture: string }, draft: KeyDraft): KeyRow[] {
  const at = (row: KeyRow) => row.instance === place.instance && row.gesture === place.gesture
  const held = rows.find(at)
  const own = { simpler: false, outdated: false, unknown_lamp: false, same: draft.same, action: draft.deed }
  const without_controller = draft.same ? (held?.without_controller ?? null) : own
  const row = { ...place, events_ready: true, rules: [], ...held, action: draft.action, room: draft.room, master: draft.master, without_controller }
  return [...rows.filter((one) => !at(one)), row]
}

function whole(action: KeyAction | null): KeyAction | null {
  return action?.kind === 'commands' && action.depends_on === null ? { ...action, dark: [] } : action
}

function asked({ action, room, master }: Pick<KeyDraft, 'action' | 'room' | 'master'>): KeySaveBody {
  if (room !== null) return { room, replace: true }
  return master === null ? { action: whole(action) } : { master, replace: true }
}

export function saveBody(draft: KeyDraft, ownPart: boolean): KeySaveBody {
  const work = asked(draft)
  if (!ownPart) return work
  return { ...work, without_controller: draft.same ? { same: true } : { same: false, action: draft.deed } }
}

export function ownBody(draft: KeyDraft, held: KeyRow | undefined): KeySaveBody {
  return { ...asked(draftOf(held)), without_controller: { same: false, action: draft.deed } }
}

export function ruleTurnBody(row: KeyRow): KeySaveBody {
  const alone = row.without_controller
  return alone === null ? { action: null } : { action: null, without_controller: { same: false, action: alone.action } }
}

const NAME = /rule\s+"([^"]*)"/g
const namesIn = (text: string) => [...text.matchAll(NAME)].map(([, name]) => name)

export function ruleToAdd(source: string, rule: string, name: string): string | null {
  const taken = namesIn(source)
  for (let copy = 1; copy <= taken.length + 1; copy++) {
    const own = copy === 1 ? rule : rule.replaceAll(`"${name}`, `"${name} (${copy})`)
    if (source.includes(own.trimEnd())) return null
    if (!namesIn(own).some((one) => taken.includes(one))) return own
  }
  return rule
}

export function withRule(source: string, rule: string): string {
  const text = source.trimEnd()
  return text === '' ? rule : `${text}\n\n${rule}`
}

const BLUE = 0
const BYTE = 8
const CHANNEL = 0xff
const LAST_CHANNEL = 254

export function rgbOf(hex: string): [number, number, number] {
  const packed = Number.parseInt(hex.slice(1), 16)
  const channel = (shift: number) => Math.min((packed >> shift) & CHANNEL, LAST_CHANNEL)
  return [channel(BYTE + BYTE), channel(BYTE), channel(BLUE)]
}

export function hexOf(rgb: readonly number[]): string {
  return `#${rgb.map((channel) => channel.toString(16).padStart(2, '0')).join('')}`
}
