import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonCondition, ButtonDeed, ButtonStep, KeyAction, KeyDetail, KeyIndicator, KeyMaster, KeyRoom, KeyRow, KeySaveBody, KeyStep, OperationAccepted, Room } from '../api/types'
import { Notice } from '../components/notice'
import { Chips } from '../components/chips'
import { Clock, Num } from '../components/number-text'
import { LevelField } from '../components/level-field'
import { SaveFoot } from '../components/save-bar'
import { Select } from '../components/select'
import { Switch } from '../components/switch'
import { Card, FieldRow } from '../components/ui'
import { ADAPTER, SCENE_COUNT } from '../format'
import type { AskToLeave } from '../route-hold'
import { nav } from '../router'
import { handOffRule, keyRuleSkeleton } from '../rule-handoff'
import { errorMessage, mutateBusy, notify, opCommitted, trackOp } from '../toast'
import { Shape } from './button-keys'
import { ColourPick, KelvinOfMirek, OnePlace, type Place, Places, ScenePick, Steps } from './key-fields'
import { type Dims, dimsTheRoom, oneWayAction, oneWayOf } from './key-dims'
import {
  type Choice,
  type DeedChoice,
  type KeyDraft,
  type NightVerb,
  type RoomChoice,
  type TurnChoice,
  type Way,
  HOLD,
  TURN_CHOICES,
  KELVIN,
  MAX_STEPS,
  MAX_TARGETS,
  WAYS,
  actionOf,
  choiceOf,
  choicesFor,
  deedChoice,
  deedChoicesFor,
  deedFor,
  ownProblem,
  draftOf,
  draftProblem,
  isUnsaved,
  masterFor,
  newStep,
  owed,
  ownBody,
  roomChoice,
  roomChoicesFor,
  roomFor,
  ruleToAdd,
  ruleTurnBody,
  saveBody,
  turnChoice,
  turnFor,
  turnsTheNight,
  wayOf,
  withRule,
} from './key-form'
import type { Lights } from './key-names'
import { leftOut, leftOutText } from './key-room-view'
import { SentFrames } from './key-sent-row'
import { aloneSentence, aloneText, deedOf, followsOnceSaved, hasWork, isTurn, masterCalled, masterText, placeName, roomCalled, rulesText, simpleOf, targetName, turnDeed, turnOf } from './key-view'
import { HowFast } from './room-fade'

const DEFAULT_LEVEL = 200
const MAX_SECONDS = 86_400

export interface KeyPlace {
  short: number
  instance: number
  gesture: string
}

const LEVEL_CHOICES: readonly (readonly [boolean, string])[] = [
  [false, 'Last level'],
  [true, 'Set level'],
]

function LevelChoice({ label, level, change }: { label: string; level: number | null; change: (level: number | null) => void }) {
  return (
    <FieldRow label={label}>
      <Chips label={label} choices={LEVEL_CHOICES} on={level !== null} pick={(set) => change(set ? DEFAULT_LEVEL : null)} />
      {level !== null && <LevelField label={label} level={level} least={1} set={change} />}
    </FieldRow>
  )
}

function ScenesPick({ action, lights, change }: { action: Extract<KeyAction, { kind: 'next_scene' }>; lights: Lights; change: (action: KeyAction) => void }) {
  const groups = [{ label: 'Scenes', options: Array.from({ length: SCENE_COUNT }, (_, scene) => ({ value: scene, label: lights.names.scenes.get(scene) || `scene ${scene}` })) }]
  return (
    <FieldRow label="Scenes" hint="A press goes to the next one, after the last comes the first.">
      <Places
        label="scenes"
        values={action.scenes}
        text={(scene) => lights.names.scenes.get(scene) || `scene ${scene}`}
        groups={groups}
        most={SCENE_COUNT}
        change={(scenes) => change({ ...action, scenes })}
      />
    </FieldRow>
  )
}

function Repeats({ gesture, value, change }: { gesture: string; value: boolean; change: (repeats: boolean) => void }) {
  if (gesture !== HOLD) return null
  return (
    <FieldRow label="Repeat while held" hint="The commands go again at every repeat of the hold, until the key is let go.">
      <Switch label="Repeat while held" on={value} onToggle={() => change(!value)} />
    </FieldRow>
  )
}

type CommandsAction = Extract<KeyAction, { kind: 'commands' }>

function CommandsForm({ gesture, action, lights, change }: { gesture: string; action: CommandsAction; lights: Lights; change: (action: KeyAction) => void }) {
  const steps = (branch: 'lit' | 'dark') => (
    <Steps<KeyStep> steps={action[branch]} names={lights.names} groups={lights.forActions} change={(list) => change({ ...action, [branch]: list })} />
  )
  const first = action.lit.find((step) => step.target)?.target
  return (
    <>
      <FieldRow label="Depends on" hint="The controller knows without asking whether it is on.">
        <OnePlace
          label="Depends on"
          value={action.depends_on}
          text={(target) => targetName(target, lights.names)}
          groups={lights.forActions}
          none="nothing"
          pick={(depends_on) => change({ ...action, depends_on, dark: depends_on === null || action.dark.length > 0 ? action.dark : [newStep(first)] })}
        />
      </FieldRow>
      {action.depends_on !== null && <div class="branch">If it is on</div>}
      {steps('lit')}
      {action.depends_on !== null && <div class="branch">If it is off</div>}
      {action.depends_on !== null && steps('dark')}
      <Repeats gesture={gesture} value={action.repeats} change={(repeats) => change({ ...action, repeats })} />
    </>
  )
}

interface OperandsProps {
  gesture: string
  action: KeyAction
  change: (action: KeyAction) => void
  lights: Lights
}

function Operands({ gesture, action, change, lights }: OperandsProps) {
  switch (action.kind) {
    case 'toggle':
      return <LevelChoice label="Turn on at" level={action.level} change={(level) => change({ ...action, level })} />
    case 'on':
      return (
        <FieldRow label="Turn on at">
          <LevelField label="Turn on at" level={action.level} least={1} set={(level) => change({ ...action, level })} />
        </FieldRow>
      )
    case 'scene':
      return (
        <FieldRow label="Scene">
          <ScenePick value={action.scene} names={lights.names} pick={(scene) => change({ ...action, scene })} />
        </FieldRow>
      )
    case 'temperature':
      return (
        <>
          <FieldRow label="Colour temperature">
            <Num label="Colour temperature" value={action.kelvin} {...KELVIN} step={100} change={(kelvin) => change({ ...action, kelvin })} />
            <span class="unit">K</span>
          </FieldRow>
          <LevelChoice label="Level" level={action.level} change={(level) => change({ ...action, level })} />
        </>
      )
    case 'colour':
      return (
        <>
          <FieldRow label="Colour">
            <ColourPick value={action.rgb} pick={(rgb) => change({ ...action, rgb })} />
          </FieldRow>
          <LevelChoice label="Level" level={action.level} change={(level) => change({ ...action, level })} />
        </>
      )
    default:
      return <TimedOperands gesture={gesture} action={action} change={change} lights={lights} />
  }
}

function TimedOperands({ gesture, action, change, lights }: OperandsProps) {
  switch (action.kind) {
    case 'on_then_off':
      return (
        <>
          <LevelChoice label="Turn on at" level={action.level} change={(level) => change({ ...action, level })} />
          <FieldRow label="Off after">
            <Num label="Off after, seconds" value={action.seconds} min={1} max={MAX_SECONDS} change={(seconds) => change({ ...action, seconds })} />
            <span class="unit">s</span>
          </FieldRow>
        </>
      )
    case 'night':
      return (
        <>
          <LevelChoice label="By day" level={action.level} change={(level) => change({ ...action, level })} />
          <FieldRow label="By night">
            <LevelField label="By night" level={action.night_level} least={1} set={(night_level) => change({ ...action, night_level })} />
          </FieldRow>
          <FieldRow label="Night">
            <Clock label="Night starts at" value={action.from} change={(from) => change({ ...action, from })} />
            –
            <Clock label="Night ends at" value={action.to} change={(to) => change({ ...action, to })} />
          </FieldRow>
        </>
      )
    case 'next_scene':
      return <ScenesPick action={action} lights={lights} change={change} />
    case 'commands':
      return <CommandsForm gesture={gesture} action={action} lights={lights} change={change} />
    case 'turn_temperature':
      return (
        <FieldRow label="From, to">
          <Num label="From" value={action.from_kelvin} {...KELVIN} step={100} change={(from_kelvin) => change({ ...action, from_kelvin })} />
          –
          <Num label="To" value={action.to_kelvin} {...KELVIN} step={100} change={(to_kelvin) => change({ ...action, to_kelvin })} />
          <span class="unit">K</span>
        </FieldRow>
      )
    default:
      return null
  }
}

function LampsField({ action, asList, change, lights }: { action: KeyAction; asList: boolean; change: (action: KeyAction) => void; lights: Lights }) {
  const held = asList ? null : oneWayOf(action)
  const targets = held ? held.targets : 'targets' in action ? action.targets : null
  if (targets === null) return null
  const scenic = action.kind === 'scene' || action.kind === 'next_scene'
  const turnsAColour = action.kind === 'turn_temperature' || action.kind === 'turn_colour'
  return (
    <FieldRow label="Lamps" hint={turnsAColour ? 'Lamps that cannot do it stay as they are.' : undefined}>
      <Places
        label="lamps"
        values={targets}
        text={(target) => targetName(target, lights.names)}
        groups={scenic ? lights.forScenes : lights.forActions}
        most={action.kind === 'next_scene' ? 1 : MAX_TARGETS}
        change={(targets) => change(held ? oneWayAction(held.way, targets) : ({ ...action, targets } as KeyAction))}
      />
    </FieldRow>
  )
}

function writeRule({ short, instance, gesture }: KeyPlace, name: string) {
  handOffRule(keyRuleSkeleton(short, instance, gesture, name))
  nav('/rules')
}

function RulesNote({ place, row, acts }: { place: KeyPlace; row: KeyRow; acts: boolean }) {
  const one = row.rules.length === 1
  return (
    <Notice tone="note">
      {rulesText(row.rules)} in the <a href="#/rules">rules</a> start{one ? 's' : ''} from this too
      {acts ? <span class="lost">: the action and the rule{one ? '' : 's'} both run</span> : ''}.
      {!acts && !row.events_ready && (
        <span class="lost">
          {' '}
          The event does not reach the controller yet: press «Set up events» and open the gesture in the filter on{' '}
          <a href={`#/input-devices/${place.short}/${place.instance}`}>Advanced</a>.
        </span>
      )}
    </Notice>
  )
}

type Does = Choice | RoomChoice | 'master' | 'rule'

const ROOM_CHOICES: ReadonlySet<Does> = new Set(['room', 'room_dim_up', 'room_dim_down', 'room_dim', 'good_night', 'good_morning'])
const listed = <T extends Does>(choices: readonly (readonly [T, string])[]) => choices.map(([value, label]) => ({ value: value as Does, label }))

interface ActionPickProps {
  gesture: string
  draft: KeyDraft
  stored: KeyAction | null
  asList: boolean
  lights: Lights
  pick: (does: Does) => void
}

function ActionPick({ gesture, draft, stored, asList, lights, pick }: ActionPickProps) {
  const held = asList ? 'commands' : choiceOf(draft.action)
  const does = draft.room ? roomChoice(draft.room) : draft.master ? 'master' : held
  if (isTurn(gesture)) {
    return (
      <FieldRow label="Changes">
        <Select<Does> label="Changes" value={does} choices={[['none', 'Nothing'], ...choicesFor(gesture)]} pick={pick} />
      </FieldRow>
    )
  }
  const isThereARoom = lights.rooms.length > 0 || (draft.room?.room_id ?? null) !== null
  const rooms = isThereARoom || draft.room ? roomChoicesFor(gesture, isThereARoom) : []
  const isThereAMaster = lights.masters.length > 0 || draft.master !== null
  const groups = [
    { label: 'Room', options: listed(rooms) },
    { label: 'Several rooms', options: listed(isThereAMaster ? [['master', masterText('toggle')]] : []) },
    { label: 'Actions', options: listed(choicesFor(gesture, [held, choiceOf(stored)])) },
    { label: 'Rules', options: listed([['rule', 'Rule as text…']]) },
  ]
  return (
    <FieldRow label="Action">
      <OnePlace<Does> label="Action" value={does === 'none' ? null : does} text={String} groups={groups} none="Nothing" pick={(picked) => pick(picked ?? 'none')} />
    </FieldRow>
  )
}

const LIGHTS = [
  ['either', 'usual or night'],
  ['usual', 'usual even at night'],
] as const

const TAKEN_BY_THE_LIGHT = 'Usual even at night always switches on'

const WHERE = [
  ['house', 'the whole house'],
  ['room', 'one room'],
] as const

type Where = (typeof WHERE)[number][0]

const NIGHT_HINTS: Record<NightVerb, Record<Where, string>> = {
  good_night: {
    house: 'Switches it off and begins the night there. Nightlights are left alone.',
    room: 'Switches it off and begins the night there and in the rooms it takes along. Nightlights are left alone.',
  },
  good_morning: {
    house: 'Ends the night and switches nothing. Rooms whose night begins by itself keep it, and so do the rooms they take along.',
    room: 'Ends the night there and switches nothing. The rooms it takes along follow, unless the whole house is at night.',
  },
}

const DIM_HINTS: Record<Dims, string> = {
  dim_up: 'Its lit lamps. In the dark, those of the column in force, from the minimum.',
  dim_down: 'Its lit lamps, no lower than their minimum. Nothing goes out, and a dark room stays dark.',
  dim: 'Its lit lamps. In the dark the whole room comes on first.',
}

const MASTER_HINTS: Record<Way, string> = {
  toggle: 'Puts its list out in order, or lights it in the reverse order. Pressed again on the way, it turns back.',
  on: 'Lights its list. Pressed again on the way, it changes nothing.',
  off: 'Puts its list out. Pressed again on the way, it changes nothing.',
}

function MasterForm({ master, lights, change }: { master: KeyMaster; lights: Lights; change: (master: KeyMaster) => void }) {
  const known = lights.masters.map(({ id, name }) => [String(id), name] as const)
  const held = String(master.master_id)
  const choices = known.some(([id]) => id === held) ? known : [[held, masterCalled(master.master_id, lights.names)] as const, ...known]
  const way = wayOf(master.verb)
  return (
    <>
      <FieldRow label="Master switch">
        <Select label="Master switch" value={held} choices={choices} pick={(id) => change({ ...master, master_id: Number(id) })} />
      </FieldRow>
      <FieldRow label="The key" hint={MASTER_HINTS[way]}>
        <Chips label="The key" choices={WAYS} on={way} pick={(verb) => change({ ...master, verb })} />
      </FieldRow>
    </>
  )
}

const NO_ROOM_YET = 'There is no room yet'

interface RoomFormProps {
  room: KeyRoom
  lights: Lights
  change: (room: KeyRoom) => void
}

function RoomSelect({ room, lights, change }: RoomFormProps) {
  const known = lights.rooms.map(({ id, name }) => [String(id), name] as const)
  const held = String(room.room_id)
  const choices = known.some(([id]) => id === held) ? known : [[held, roomCalled(room.room_id, lights.names)] as const, ...known]
  return <Select label="Room" value={held} choices={choices} pick={(id) => change({ ...room, room_id: Number(id) })} />
}

function NightForm({ verb, ...props }: RoomFormProps & { verb: NightVerb }) {
  const { room, lights, change } = props
  const first = lights.rooms[0]?.id ?? null
  const chosen: Where = room.room_id === null ? 'house' : 'room'
  return (
    <FieldRow label="Where" hint={NIGHT_HINTS[verb][chosen]}>
      <Chips
        label="Where"
        choices={WHERE}
        on={chosen}
        blocked={(where) => (where === 'room' && first === null && chosen === 'house' ? NO_ROOM_YET : null)}
        pick={(where) => change({ ...room, room_id: where === 'house' ? null : first })}
      />
      {room.room_id !== null && <RoomSelect {...props} />}
    </FieldRow>
  )
}

function RoomForm(props: RoomFormProps) {
  const { room, lights, change } = props
  if (turnsTheNight(room.verb)) return <NightForm {...props} verb={room.verb} />
  const dims = dimsTheRoom(room.verb) ? DIM_HINTS[room.verb] : null
  const usual = room.verb === 'usual_on'
  const way = wayOf(room.verb)
  return (
    <>
      <FieldRow label="Room" hint={dims ?? undefined}>
        <RoomSelect {...props} />
      </FieldRow>
      {dims !== null && room.room_id !== null && <HowFast key={room.room_id} roomId={room.room_id} name={roomCalled(room.room_id, lights.names)} />}
      {dims === null && (
        <FieldRow label="The key" hint={way === 'on' ? 'Only on, in a lit room: every lamp goes back to its level in the table.' : undefined}>
          <Chips
            label="The key"
            choices={WAYS}
            on={way}
            blocked={(wanted) => (usual && wanted !== 'on' ? TAKEN_BY_THE_LIGHT : null)}
            pick={(verb) => change({ ...room, verb })}
          />
        </FieldRow>
      )}
      {dims === null && way !== 'off' && (
        <FieldRow label="Light" hint={`${TAKEN_BY_THE_LIGHT}.`}>
          <Chips label="Light" choices={LIGHTS} on={usual ? 'usual' : 'either'} pick={(light) => change({ ...room, verb: light === 'usual' ? 'usual_on' : 'on' })} />
        </FieldRow>
      )}
    </>
  )
}

function ActionForm({
  place,
  name,
  draft,
  row,
  change,
  lights,
  leave,
}: {
  place: KeyPlace
  name: string
  draft: KeyDraft
  row: KeyRow | undefined
  change: (draft: KeyDraft) => void
  lights: Lights
  leave: AskToLeave
}) {
  const { room, master } = draft
  const action = room || master ? null : draft.action
  const stored = row?.action ?? null
  const [chosenAsList, setAsList] = useState(() => choiceOf(draft.action) === 'commands')
  const asList = chosenAsList && action?.kind === 'commands'
  const act = (next: KeyAction | null) => change({ ...draft, room: null, master: null, action: next })
  const pick = (does: Does) => {
    if (does === 'rule') return leave(() => writeRule(place, name))
    if (does === 'master') return change({ ...draft, action: null, room: null, master: masterFor(draft, lights.masters[0]?.id) })
    if (ROOM_CHOICES.has(does)) return change({ ...draft, action: null, master: null, room: roomFor(does as RoomChoice, room, lights.rooms[0]?.id) })
    setAsList(does === 'commands')
    act(does === 'night' && stored?.kind === does ? stored : actionOf(does as Choice, action))
  }
  return (
    <>
      <ActionPick gesture={place.gesture} draft={draft} stored={stored} asList={asList} lights={lights} pick={pick} />
      {room && <RoomForm room={room} lights={lights} change={(next) => change({ ...draft, room: next })} />}
      {master && <MasterForm master={master} lights={lights} change={(next) => change({ ...draft, master: next })} />}
      {action && <LampsField action={action} asList={asList} change={act} lights={lights} />}
      {action && (asList || oneWayOf(action) === null) && <Operands gesture={place.gesture} action={action} change={act} lights={lights} />}
      {hasWork(draft) && place.gesture === 'double_press' && (
        <Notice tone="note">
          A single press of this key then waits for a possible second one. The time is on{' '}
          <a href={`#/input-devices/${place.short}/${place.instance}`}>Advanced</a>.
        </Notice>
      )}
      {place.gesture === 'push_and_turn' && <div class="empty">A push that turns the knob is neither a press nor a hold.</div>}
      {row !== undefined && row.rules.length > 0 && <RulesNote place={place} row={row} acts={hasWork(draft)} />}
    </>
  )
}

interface DeedProps {
  gesture: string
  deed: ButtonDeed
  change: (deed: ButtonDeed) => void
  lights: Lights
}

const MAX_COLOURED = MAX_STEPS / 2

function DeedForm({ asList, ...props }: DeedProps & { asList: boolean }) {
  const { deed, change, lights } = props
  const simple = asList ? null : simpleOf(deed)
  if (simple === null) return <DeedSteps {...props} />
  const coloured = simple.kind === 'temperature' || simple.kind === 'colour'
  const most = coloured && simple.level !== null ? MAX_COLOURED : MAX_TARGETS
  const put = (part: Partial<typeof simple>) => {
    const asksTheFirst = JSON.stringify(simple.ask) === JSON.stringify(simple.targets[0])
    const ask = part.targets && asksTheFirst ? part.targets[0] : simple.ask
    change(deedOf({ ...simple, ask, ...part }))
  }
  const text = (place: NonNullable<ButtonStep['target']>) => placeName(place, lights.names)
  return (
    <>
      <FieldRow label="Lamps">
        <Places label="lamps" values={simple.targets} text={text} groups={lights.forTheButton} most={most} change={(targets) => targets.length > 0 && put({ targets })} />
      </FieldRow>
      {simple.kind === 'toggle' && (
        <FieldRow label="Ask if it is on" hint={simple.ask === null ? REMEMBERED : ASKED}>
          <OnePlace label="Ask if it is on" value={simple.ask} text={text} groups={lights.forTheButton} none="Do not ask" pick={(ask) => put({ ask })} />
        </FieldRow>
      )}
      {(simple.kind === 'toggle' || simple.kind === 'on') && <LevelChoice label="Turn on at" level={simple.level} change={(level) => put({ level })} />}
      {simple.kind === 'temperature' && (
        <FieldRow label="Colour temperature">
          <KelvinOfMirek label="Colour temperature" mirek={simple.mirek} change={(mirek) => put({ mirek })} />
          <span class="unit">K</span>
        </FieldRow>
      )}
      {simple.kind === 'colour' && (
        <FieldRow label="Colour">
          <ColourPick value={simple.rgb} pick={(rgb) => put({ rgb })} />
        </FieldRow>
      )}
      {coloured && <LevelChoice label="Level" level={simple.level} change={(level) => put({ level })} />}
      {simple.kind === 'scene' && (
        <FieldRow label="Scene">
          <ScenePick value={simple.scene} names={lights.names} pick={(scene) => put({ scene })} />
        </FieldRow>
      )}
    </>
  )
}

const MEMORY = 'remembered'

function askedOf(condition: ButtonCondition): Place | typeof MEMORY | null {
  if (condition.kind === 'lamp') return condition.target
  return condition.kind === MEMORY ? MEMORY : null
}

function withAsked(deed: ButtonDeed, asked: Place | typeof MEMORY | null): ButtonDeed {
  if (asked === null) return { ...deed, condition: { kind: 'always' }, dark: [] }
  return { ...deed, condition: asked === MEMORY ? { kind: MEMORY } : { kind: 'lamp', target: asked } }
}

function DeedSteps({ gesture, deed, change, lights }: DeedProps) {
  const { condition } = deed
  const memory = { label: 'Without asking', options: [{ value: MEMORY, label: 'its own last press' } as const] }
  const two = condition.kind !== 'always'
  const steps = (branch: 'lit' | 'dark') => (
    <Steps<ButtonStep> own steps={deed[branch]} names={lights.names} groups={lights.forTheButton} change={(list) => change({ ...deed, [branch]: list })} />
  )
  return (
    <>
      <FieldRow label="Depends on" hint="The button asks the lamp if it is on, or goes by its own last press, and picks one of two lists.">
        <OnePlace<Place | typeof MEMORY>
          label="Depends on"
          value={askedOf(condition)}
          text={(asked) => (asked === MEMORY ? 'its own last press' : placeName(asked, lights.names))}
          groups={[memory, ...lights.forTheButton]}
          none="nothing: one list"
          pick={(asked) => change(withAsked(deed, asked))}
        />
      </FieldRow>
      {two && <div class="branch">If it is on</div>}
      {steps('lit')}
      {two && <div class="branch">If it is off</div>}
      {two && steps('dark')}
      <Repeats gesture={gesture} value={deed.repeats} change={(repeats) => change({ ...deed, repeats })} />
    </>
  )
}

interface AloneProps {
  gesture: string
  draft: KeyDraft
  row: KeyRow | undefined
  change: (draft: KeyDraft) => void
  lights: Lights
}

const ASKED = 'The button asks before it switches: if a lamp is on, it switches off, otherwise on.'
const REMEMBERED =
  'The button goes by its own last press. After another switch or the controller changed the light, its first press may do nothing.'

const TURN_WAYS = [
  ['cooler', 'Cooler'],
  ['warmer', 'Warmer'],
] as const

function TurnForm({ draft, hint, change, lights }: Omit<AloneProps, 'row' | 'gesture'> & { hint: string }) {
  const put = (deed: ButtonDeed | null) => change({ ...draft, same: false, deed })
  const kind = turnChoice(draft.deed)
  const custom = kind === 'own' ? ([['own', 'Commands of its own']] as const) : []
  const turn = draft.deed && turnOf(draft.deed)
  const text = (place: Place) => placeName(place, lights.names)
  return (
    <>
      <FieldRow label="Changes" hint={hint}>
        <Select<TurnChoice> label="Changes" value={kind} choices={[['none', 'Nothing'], ...TURN_CHOICES, ...custom]} pick={(choice) => put(turnFor(choice, draft.deed))} />
      </FieldRow>
      {turn && (
        <FieldRow label="Lamps">
          <Places label="lamps" values={turn.targets} text={text} groups={lights.forTheButton} most={MAX_TARGETS} change={(targets) => targets.length > 0 && put(turnDeed({ ...turn, targets }))} />
        </FieldRow>
      )}
      {turn?.kind === 'turn_temperature' && (
        <FieldRow label="Turning right" hint="A button steps as far as each lamp can go: it knows no other limits.">
          <Select label="Turning right" value={turn.warms ? 'warmer' : 'cooler'} choices={TURN_WAYS} pick={(way) => put(turnDeed({ ...turn, warms: way === 'warmer' }))} />
        </FieldRow>
      )}
    </>
  )
}

function OwnForm(props: Omit<AloneProps, 'row'> & { hint: string }) {
  return isTurn(props.gesture) ? <TurnForm {...props} /> : <PressForm {...props} />
}

function PressForm({ gesture, draft, hint, change, lights }: Omit<AloneProps, 'row'> & { hint: string }) {
  const [asList, setAsList] = useState(() => deedChoice(draft.deed) === 'commands')
  const put = (deed: ButtonDeed | null) => change({ ...draft, same: false, deed })
  const choose = (choice: DeedChoice) => {
    setAsList(choice === 'commands')
    put(deedFor(choice, draft.deed))
  }
  return (
    <>
      <FieldRow label="Action" hint={hint}>
        <Select label="Action" value={asList ? 'commands' : deedChoice(draft.deed)} choices={deedChoicesFor(gesture)} pick={choose} />
      </FieldRow>
      {draft.deed && <DeedForm gesture={gesture} deed={draft.deed} asList={asList} change={put} lights={lights} />}
    </>
  )
}

function AloneForm({ gesture, draft, row, change, lights }: AloneProps) {
  const follows = row?.without_controller?.simpler
    ? 'The button cannot do that one itself, this is the closest.'
    : 'It follows the action. Change it here to do something else.'
  const hint = draft.same ? follows : 'Set here, so it no longer follows the action.'
  const limited = draft.same && draft.action?.kind === 'turn_temperature'
  return (
    <>
      <FieldRow label="Same as with the controller" hint={hint}>
        <Switch label="Same as with the controller" on={draft.same} onToggle={() => change({ ...draft, same: !draft.same })} />
      </FieldRow>
      {draft.same ? (
        <div class="empty">
          {aloneSentence(draft, row, lights.names)}
          {limited && '. The button steps as far as each lamp can go: it knows no other limits.'}
        </div>
      ) : (
        <OwnForm
          gesture={gesture}
          draft={draft}
          hint="The button does it itself, only when the controller does not answer."
          change={change}
          lights={lights}
        />
      )}
    </>
  )
}

export async function stored(answer: Promise<KeyDetail | KeyIndicator | OperationAccepted>, what = 'key'): Promise<boolean> {
  const got = await answer
  if ('operation_id' in got) return opCommitted(await trackOp(what, got))
  notify(what, 'succeeded', 'Saved')
  return true
}

interface TurnProps {
  place: KeyPlace
  row: KeyRow
  busy: boolean
  run: (job: () => Promise<boolean>) => Promise<boolean>
}

const BOTH_RUN = 'The rule is in the rules, and the action is still on the key: both run. Turn it again to take the action off the key.'

function useRuleText({ short, instance, gesture }: KeyPlace, action: KeyAction | null): string | null {
  const [text, setText] = useState<string | null>(null)
  const held = JSON.stringify(action)
  useEffect(() => {
    let wanted = true
    setText(null)
    const read = async () => {
      const detail = await api.key(ADAPTER, short, instance, gesture).catch(() => null)
      if (wanted) setText(detail?.rule_text ?? null)
    }
    void read()
    return () => void (wanted = false)
  }, [short, instance, gesture, held])
  return text
}

async function addRule(text: string, name: string): Promise<boolean> {
  const { source, revision } = await api.rules()
  const rule = ruleToAdd(source, text, name)
  return rule === null || opCommitted(await trackOp('rules', await api.putRules(withRule(source, rule), revision)))
}

async function clearKey({ short, instance, gesture }: KeyPlace, row: KeyRow): Promise<boolean> {
  try {
    return await stored(api.saveKey(ADAPTER, short, instance, gesture, ruleTurnBody(row)))
  } catch (error) {
    notify('key', 'failed', errorMessage(error))
    return false
  }
}

function RuleTurn({ place, row, busy, run }: TurnProps) {
  const [asked, setAsked] = useState(false)
  const text = useRuleText(place, row.action)
  if (text === null) return null
  const turn = async () => {
    if (!(await addRule(text, `key s${place.short}-i${place.instance} ${place.gesture}`))) return false
    const cleared = await clearKey(place, row)
    if (!cleared) notify('Turn into a rule', 'failed', BOTH_RUN)
    return cleared
  }
  if (!asked)
    return (
      <button class="btn ghost" disabled={busy} onClick={() => setAsked(true)}>
        Turn into a rule…
      </button>
    )
  return (
    <>
      <span>The action moves to the rules as text. There is no way back.</span>
      <button class="btn ghost" disabled={busy} onClick={() => setAsked(false)}>
        No
      </button>
      <button class="btn" disabled={busy} onClick={() => void run(turn).then((done) => done && nav('/rules'))}>
        Turn
      </button>
    </>
  )
}

function LastCommandHint({ short }: { short: number }) {
  return (
    <Notice tone="note">
      This is the last command of the button, and one that always acts itself needs at least one. Change it, give another
      key a command first, or choose another mode on <a href={`#/input-devices/${short}/settings`}>Settings</a>.
    </Notice>
  )
}

const ALONE_FOR_A_MASTER = 'What the button does itself then: the first eight lights in one step, without pauses. It reaches no cluster channel.'

function aloneHint({ room: led, master }: KeyDraft, { rooms, names }: Lights): string {
  if (master) return ALONE_FOR_A_MASTER
  if (led?.verb === 'good_night' && led.room_id === null) return 'What the button does itself then, nightlights and lamps in no room too.'
  const room: Room | undefined = led ? rooms.find(({ id }) => id === led.room_id) : undefined
  const rows = led?.verb === 'good_morning' ? [] : (room?.rows.filter((row) => led?.verb !== 'good_night' || !row.nightlight) ?? [])
  const less = leftOutText(leftOut({ rows }).map(({ target }) => targetName(target, names)))
  return ['What the button does itself then.', less].filter(Boolean).join(' ')
}

export interface KeyWork {
  draft: KeyDraft | null
  setDraft: (draft: KeyDraft | null) => void
  busy: boolean
  setBusy: (busy: boolean) => void
  leave: AskToLeave
}

export function KeyEditor({
  place,
  title,
  shape,
  row,
  alone,
  group,
  silent,
  ownPart,
  itself,
  picked,
  lights,
  locked,
  work: { draft: kept, setDraft, busy, setBusy, leave },
  showAlone,
  reload,
}: {
  place: KeyPlace
  title: string
  shape: readonly ('tap' | 'long')[]
  row: KeyRow | undefined
  alone: boolean
  group: number | null
  silent: boolean
  ownPart: boolean
  itself: { held: KeyRow | undefined; last: boolean } | null
  picked: boolean
  lights: Lights
  locked: boolean
  work: KeyWork
  showAlone: (alone: boolean) => void
  reload: () => Promise<unknown>
}) {
  const card = useRef<HTMLElement>(null)
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (!picked) return
    card.current?.scrollIntoView({ block: 'nearest' })
    heading.current?.focus({ preventScroll: true })
  }, [picked])
  const [formAge, renew] = useState(0)
  const done = () => {
    setDraft(null)
    renew((age) => age + 1)
    document.querySelector<HTMLElement>('.krow[aria-current="true"]')?.focus()
  }
  const draft = kept ?? draftOf(row)
  const unsaved = isUnsaved(draft, row)
  const problem = draftProblem(draft) ?? (draft.same ? null : ownProblem(draft.deed, itself?.last ?? false))
  const debt = unsaved ? null : owed(row)
  const run = async (job: () => Promise<boolean>) => {
    let done = false
    await mutateBusy('key', setBusy, async () => void (done = await job()))
    await reload()
    return done
  }
  const save = async () => {
    const send = (body: KeySaveBody) => stored(api.saveKey(ADAPTER, place.short, place.instance, place.gesture, body))
    if (await run(() => send(itself ? ownBody(draft, itself.held) : saveBody(draft, ownPart)))) done()
  }
  return (
    <Card
      as="aside"
      box={card}
      heading={heading}
      title={alone && !itself ? `${title} · without the controller` : title}
      action={<Shape shape={shape} />}
    >
      <fieldset key={formAge} disabled={busy || locked}>
        {itself && (
          <OwnForm
            gesture={place.gesture}
            draft={draft}
            hint="The button sends it itself, always."
            change={setDraft}
            lights={lights}
          />
        )}
        {!itself && alone && (
          <AloneForm gesture={place.gesture} draft={draft} row={row} change={setDraft} lights={lights} />
        )}
        {!itself && !alone && (
          <ActionForm place={place} name={title} draft={draft} row={row} change={setDraft} lights={lights} leave={leave} />
        )}
      </fieldset>
      {(alone || itself) && !silent && draft.deed && problem === null && !followsOnceSaved(draft, row) && <SentFrames deed={draft.deed} group={group} />}
      {itself?.last && <LastCommandHint short={place.short} />}
      {!alone && ownPart && (
        <FieldRow label="Without the controller" hint={aloneHint(draft, lights)}>
          <button class="btn sm ghost" onClick={() => showAlone(true)}>
            {aloneText(draft, row, lights.names)}
          </button>
        </FieldRow>
      )}
      <SaveFoot busy={busy} unsaved={unsaved} closed={locked || (!unsaved && debt === null) || problem !== null} discard={done} save={() => void save()}>
        {!alone && !unsaved && row?.action && row.room === null && row.master === null && <RuleTurn place={place} row={row} busy={busy || locked} run={run} />}
        {unsaved && <span class="lost">{problem ?? 'Not saved'}</span>}
        {debt && <span class="lost">{debt}</span>}
      </SaveFoot>
    </Card>
  )
}
