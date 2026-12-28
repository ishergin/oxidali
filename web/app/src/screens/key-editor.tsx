import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonCondition, ButtonDeed, ButtonStep, KeyAction, KeyDetail, KeyIndicator, KeyRow, KeySaveBody, KeyStep, OperationAccepted } from '../api/types'
import { ADAPTER, SCENE_COUNT } from '../format'
import { type AskToLeave, nav } from '../router'
import { handOffRule, keyRuleSkeleton } from '../rule-handoff'
import { errorMessage, mutateBusy, notify, opCommitted, trackOp } from '../toast'
import { Shape } from './button-keys'
import { ColourPick, Field, KelvinOfMirek, Level, Num, OnePlace, type Place, Places, ScenePick, Select, Steps, YesNo } from './key-fields'
import {
  type Choice,
  type DeedChoice,
  type KeyDraft,
  type TurnChoice,
  HOLD,
  TURN_CHOICES,
  KELVIN,
  MAX_STEPS,
  MAX_TARGETS,
  actionOf,
  choicesFor,
  deedChoice,
  deedChoicesFor,
  deedFor,
  ownProblem,
  draftOf,
  isUnsaved,
  newStep,
  owed,
  ownBody,
  problemOf,
  ruleToAdd,
  ruleTurnBody,
  saveBody,
  turnChoice,
  turnFor,
  withRule,
} from './key-form'
import type { Lights } from './key-names'
import { SentFrames } from './key-sent-row'
import { aloneSentence, aloneText, deedOf, followsOnceSaved, isTurn, placeName, rulesText, simpleOf, targetName, turnDeed, turnOf } from './key-view'

const DEFAULT_LEVEL = 200
const MAX_SECONDS = 86_400

export interface KeyPlace {
  short: number
  instance: number
  gesture: string
}

function LevelChoice({ label, level, change }: { label: string; level: number | null; change: (level: number | null) => void }) {
  return (
    <Field k={label}>
      <span class="picks" role="group" aria-label={label}>
        <button class={`selchip${level === null ? ' on' : ''}`} aria-pressed={level === null} onClick={() => change(null)}>
          Last level
        </button>
        <button class={`selchip${level === null ? '' : ' on'}`} aria-pressed={level !== null} onClick={() => change(level ?? DEFAULT_LEVEL)}>
          Set level
        </button>
      </span>
      {level !== null && <Level label={label} value={level} change={change} />}
    </Field>
  )
}

function ScenesPick({ action, lights, change }: { action: Extract<KeyAction, { kind: 'next_scene' }>; lights: Lights; change: (action: KeyAction) => void }) {
  const groups = [{ label: 'Scenes', options: Array.from({ length: SCENE_COUNT }, (_, scene) => ({ value: scene, label: lights.names.scenes.get(scene) || `scene ${scene}` })) }]
  return (
    <Field k="Scenes" hint="A press goes to the next one, after the last comes the first.">
      <Places
        label="scenes"
        values={action.scenes}
        text={(scene) => lights.names.scenes.get(scene) || `scene ${scene}`}
        groups={groups}
        most={SCENE_COUNT}
        change={(scenes) => change({ ...action, scenes })}
      />
    </Field>
  )
}

function Repeats({ gesture, value, change }: { gesture: string; value: boolean; change: (repeats: boolean) => void }) {
  if (gesture !== HOLD) return null
  return (
    <Field k="Repeat while held" hint="The commands go again at every repeat of the hold, until the key is let go.">
      <YesNo label="Repeat while held" value={value} change={change} />
    </Field>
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
      <Field k="Depends on" hint="The controller knows without asking whether it is on.">
        <OnePlace
          label="Depends on"
          value={action.depends_on}
          text={(target) => targetName(target, lights.names)}
          groups={lights.forActions}
          none="nothing"
          pick={(depends_on) => change({ ...action, depends_on, dark: depends_on === null || action.dark.length > 0 ? action.dark : [newStep(first)] })}
        />
      </Field>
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
        <Field k="Turn on at">
          <Level label="Turn on at" value={action.level} change={(level) => change({ ...action, level })} />
        </Field>
      )
    case 'scene':
      return (
        <Field k="Scene">
          <ScenePick value={action.scene} names={lights.names} pick={(scene) => change({ ...action, scene })} />
        </Field>
      )
    case 'temperature':
      return (
        <>
          <Field k="Colour temperature">
            <Num label="Colour temperature" value={action.kelvin} {...KELVIN} step={100} change={(kelvin) => change({ ...action, kelvin })} />
            <span class="unit">K</span>
          </Field>
          <LevelChoice label="Level" level={action.level} change={(level) => change({ ...action, level })} />
        </>
      )
    case 'colour':
      return (
        <>
          <Field k="Colour">
            <ColourPick value={action.rgb} pick={(rgb) => change({ ...action, rgb })} />
          </Field>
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
          <Field k="Off after">
            <Num label="Off after, seconds" value={action.seconds} min={1} max={MAX_SECONDS} change={(seconds) => change({ ...action, seconds })} />
            <span class="unit">s</span>
          </Field>
        </>
      )
    case 'night':
      return (
        <>
          <LevelChoice label="By day" level={action.level} change={(level) => change({ ...action, level })} />
          <Field k="By night">
            <Level label="By night" value={action.night_level} change={(night_level) => change({ ...action, night_level })} />
          </Field>
          <Field k="Night">
            <input class="num" type="time" aria-label="Night starts at" value={action.from} onChange={(e) => change({ ...action, from: e.currentTarget.value })} />
            –
            <input class="num" type="time" aria-label="Night ends at" value={action.to} onChange={(e) => change({ ...action, to: e.currentTarget.value })} />
          </Field>
        </>
      )
    case 'next_scene':
      return <ScenesPick action={action} lights={lights} change={change} />
    case 'commands':
      return <CommandsForm gesture={gesture} action={action} lights={lights} change={change} />
    case 'turn_temperature':
      return (
        <Field k="From, to">
          <Num label="From" value={action.from_kelvin} {...KELVIN} step={100} change={(from_kelvin) => change({ ...action, from_kelvin })} />
          –
          <Num label="To" value={action.to_kelvin} {...KELVIN} step={100} change={(to_kelvin) => change({ ...action, to_kelvin })} />
          <span class="unit">K</span>
        </Field>
      )
    default:
      return null
  }
}

function LampsField({ action, change, lights }: { action: KeyAction; change: (action: KeyAction) => void; lights: Lights }) {
  if (!('targets' in action)) return null
  const scenic = action.kind === 'scene' || action.kind === 'next_scene'
  const turnsAColour = action.kind === 'turn_temperature' || action.kind === 'turn_colour'
  return (
    <Field k="Lamps" hint={turnsAColour ? 'Lamps that cannot do it stay as they are.' : undefined}>
      <Places
        label="lamps"
        values={action.targets}
        text={(target) => targetName(target, lights.names)}
        groups={scenic ? lights.forScenes : lights.forActions}
        most={action.kind === 'next_scene' ? 1 : MAX_TARGETS}
        change={(targets) => change({ ...action, targets })}
      />
    </Field>
  )
}

function writeRule({ short, instance, gesture }: KeyPlace, name: string) {
  handOffRule(keyRuleSkeleton(short, instance, gesture, name))
  nav('/rules')
}

function RulesNote({ place, row, action }: { place: KeyPlace; row: KeyRow; action: KeyAction | null }) {
  const one = row.rules.length === 1
  return (
    <div class="hintbox">
      {rulesText(row.rules)} in the <a href="#/rules">rules</a> start{one ? 's' : ''} from this too
      {action ? <span class="lost">: the action and the rule{one ? '' : 's'} both run</span> : ''}.
      {!action && !row.events_ready && (
        <span class="lost">
          {' '}
          The event does not reach the controller yet: press «Set up events» and open the gesture in the filter on{' '}
          <a href={`#/input-devices/${place.short}/${place.instance}`}>Advanced</a>.
        </span>
      )}
    </div>
  )
}

function ActionForm({
  place,
  name,
  action,
  row,
  change,
  lights,
  leave,
}: {
  place: KeyPlace
  name: string
  action: KeyAction | null
  row: KeyRow | undefined
  change: (action: KeyAction | null) => void
  lights: Lights
  leave: AskToLeave
}) {
  const turn = isTurn(place.gesture)
  const asText = turn ? [] : [['rule', 'Rule as text…']]
  const choices = [['none', 'Nothing'], ...choicesFor(place.gesture), ...asText] as readonly (readonly [Choice | 'rule', string])[]
  const what = turn ? 'Changes' : 'Action'
  return (
    <>
      <Field k={what}>
        <Select<Choice | 'rule'>
          label={what}
          value={action?.kind ?? 'none'}
          choices={choices}
          pick={(kind) => (kind === 'rule' ? leave(() => writeRule(place, name)) : change(actionOf(kind, action)))}
        />
      </Field>
      {action && <LampsField action={action} change={change} lights={lights} />}
      {action && <Operands gesture={place.gesture} action={action} change={change} lights={lights} />}
      {action && place.gesture === 'double_press' && (
        <div class="hintbox">
          A single press of this key then waits for a possible second one. The time is on{' '}
          <a href={`#/input-devices/${place.short}/${place.instance}`}>Advanced</a>.
        </div>
      )}
      {place.gesture === 'push_and_turn' && <div class="empty">A push that turns the knob is neither a press nor a hold.</div>}
      {row !== undefined && row.rules.length > 0 && <RulesNote place={place} row={row} action={action} />}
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
      <Field k="Lamps">
        <Places label="lamps" values={simple.targets} text={text} groups={lights.forTheButton} most={most} change={(targets) => targets.length > 0 && put({ targets })} />
      </Field>
      {simple.kind === 'toggle' && (
        <Field k="Ask if it is on" hint={simple.ask === null ? REMEMBERED : ASKED}>
          <OnePlace label="Ask if it is on" value={simple.ask} text={text} groups={lights.forTheButton} none="Do not ask" pick={(ask) => put({ ask })} />
        </Field>
      )}
      {(simple.kind === 'toggle' || simple.kind === 'on') && <LevelChoice label="Turn on at" level={simple.level} change={(level) => put({ level })} />}
      {simple.kind === 'temperature' && (
        <Field k="Colour temperature">
          <KelvinOfMirek label="Colour temperature" mirek={simple.mirek} change={(mirek) => put({ mirek })} />
          <span class="unit">K</span>
        </Field>
      )}
      {simple.kind === 'colour' && (
        <Field k="Colour">
          <ColourPick value={simple.rgb} pick={(rgb) => put({ rgb })} />
        </Field>
      )}
      {coloured && <LevelChoice label="Level" level={simple.level} change={(level) => put({ level })} />}
      {simple.kind === 'scene' && (
        <Field k="Scene">
          <ScenePick value={simple.scene} names={lights.names} pick={(scene) => put({ scene })} />
        </Field>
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
      <Field k="Depends on" hint="The button asks the lamp if it is on, or goes by its own last press, and picks one of two lists.">
        <OnePlace<Place | typeof MEMORY>
          label="Depends on"
          value={askedOf(condition)}
          text={(asked) => (asked === MEMORY ? 'its own last press' : placeName(asked, lights.names))}
          groups={[memory, ...lights.forTheButton]}
          none="nothing: one list"
          pick={(asked) => change(withAsked(deed, asked))}
        />
      </Field>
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

const WAYS = [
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
      <Field k="Changes" hint={hint}>
        <Select<TurnChoice> label="Changes" value={kind} choices={[['none', 'Nothing'], ...TURN_CHOICES, ...custom]} pick={(choice) => put(turnFor(choice, draft.deed))} />
      </Field>
      {turn && (
        <Field k="Lamps">
          <Places label="lamps" values={turn.targets} text={text} groups={lights.forTheButton} most={MAX_TARGETS} change={(targets) => targets.length > 0 && put(turnDeed({ ...turn, targets }))} />
        </Field>
      )}
      {turn?.kind === 'turn_temperature' && (
        <Field k="Turning right" hint="A button steps as far as each lamp can go: it knows no other limits.">
          <Select label="Turning right" value={turn.warms ? 'warmer' : 'cooler'} choices={WAYS} pick={(way) => put(turnDeed({ ...turn, warms: way === 'warmer' }))} />
        </Field>
      )}
    </>
  )
}

function OwnForm(props: Omit<AloneProps, 'row'> & { hint: string }) {
  return isTurn(props.gesture) ? <TurnForm {...props} /> : <PressForm {...props} />
}

function PressForm({ gesture, draft, hint, change, lights }: Omit<AloneProps, 'row'> & { hint: string }) {
  const [asList, setAsList] = useState(false)
  const put = (deed: ButtonDeed | null) => change({ ...draft, same: false, deed })
  const choose = (choice: DeedChoice) => {
    setAsList(choice === 'commands')
    put(deedFor(choice, draft.deed))
  }
  return (
    <>
      <Field k="Action" hint={hint}>
        <Select label="Action" value={asList ? 'commands' : deedChoice(draft.deed)} choices={deedChoicesFor(gesture)} pick={choose} />
      </Field>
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
      <Field k="Same as with the controller" hint={hint}>
        <YesNo label="Same as with the controller" value={draft.same} change={(same) => change({ ...draft, same })} />
      </Field>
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
    <div class="hintbox">
      This is the last command of the button, and one that always acts itself needs at least one. Change it, give another
      key a command first, or choose another mode on <a href={`#/input-devices/${short}/settings`}>Settings</a>.
    </div>
  )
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
  const done = () => {
    setDraft(null)
    document.querySelector<HTMLElement>('.krow[aria-current="true"]')?.focus()
  }
  const draft = kept ?? draftOf(row)
  const unsaved = isUnsaved(draft, row)
  const problem = problemOf(draft.action) ?? (draft.same ? null : ownProblem(draft.deed, itself?.last ?? false))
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
    <aside class="card" ref={card}>
      <header>
        <h3 ref={heading} tabIndex={-1}>{alone && !itself ? `${title} · without the controller` : title}</h3>
        <span class="spacer" />
        <Shape shape={shape} />
      </header>
      <fieldset disabled={busy || locked}>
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
          <ActionForm place={place} name={title} action={draft.action} row={row} change={(action) => setDraft({ ...draft, action })} lights={lights} leave={leave} />
        )}
      </fieldset>
      {(alone || itself) && !silent && draft.deed && problem === null && !followsOnceSaved(draft, row) && <SentFrames deed={draft.deed} group={group} />}
      {itself?.last && <LastCommandHint short={place.short} />}
      {!alone && ownPart && (
        <Field k="Without the controller" hint="What the button does itself then.">
          <button class="btn sm ghost" onClick={() => showAlone(true)}>
            {aloneText(draft, row, lights.names)}
          </button>
        </Field>
      )}
      <div class="foot">
        {!alone && !unsaved && row?.action && <RuleTurn place={place} row={row} busy={busy || locked} run={run} />}
        {unsaved && <span class="lost">{problem ?? 'Not saved'}</span>}
        {debt && <span class="lost">{debt}</span>}
        <span class="footacts">
          <button class="btn ghost" disabled={busy || !unsaved} onClick={done}>
            Cancel
          </button>
          <button class="btn primary" disabled={busy || locked || (!unsaved && debt === null) || problem !== null} onClick={() => void save()}>
            {busy ? 'Saving…' : 'Save'}
          </button>
        </span>
      </div>
    </aside>
  )
}
