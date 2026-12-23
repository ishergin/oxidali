import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonDeed, ButtonStep, KeyAction, KeyDetail, KeyRow, KeySaveBody, KeyStep, OperationAccepted } from '../api/types'
import { ADAPTER, SCENE_COUNT } from '../format'
import { nav } from '../router'
import { handOffRule, keyRuleSkeleton } from '../rule-handoff'
import { mutateBusy, notify, opCommitted, trackOp } from '../toast'
import { Shape } from './button-keys'
import { ColourPick, Field, Level, Num, OnePlace, Places, ScenePick, Select, Steps } from './key-fields'
import {
  type Choice,
  type DeedChoice,
  type KeyDraft,
  KELVIN,
  MAX_TARGETS,
  actionOf,
  choicesFor,
  deedChoice,
  deedChoicesFor,
  deedFor,
  deedProblem,
  draftOf,
  isUnsaved,
  newStep,
  problemOf,
  ruleTurnBody,
  saveBody,
  withRule,
} from './key-form'
import type { Lights } from './key-names'
import { deedOf, deedTargets, deedText, placeName, simpleOf, targetName } from './key-view'

const DEFAULT_LEVEL = 200
const MAX_SECONDS = 86_400

interface KeyPlace {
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

function CommandsForm({ action, lights, change }: { action: Extract<KeyAction, { kind: 'commands' }>; lights: Lights; change: (action: KeyAction) => void }) {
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
    </>
  )
}

function Operands({ action, change, lights }: { action: KeyAction; change: (action: KeyAction) => void; lights: Lights }) {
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
      return <TimedOperands action={action} change={change} lights={lights} />
  }
}

function TimedOperands({ action, change, lights }: { action: KeyAction; change: (action: KeyAction) => void; lights: Lights }) {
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
      return <CommandsForm action={action} lights={lights} change={change} />
    default:
      return null
  }
}

function LampsField({ action, change, lights }: { action: KeyAction; change: (action: KeyAction) => void; lights: Lights }) {
  if (!('targets' in action)) return null
  const scenic = action.kind === 'scene' || action.kind === 'next_scene'
  return (
    <Field k="Lamps">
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

function ActionForm({
  place,
  name,
  action,
  rules,
  change,
  lights,
}: {
  place: KeyPlace
  name: string
  action: KeyAction | null
  rules: readonly string[]
  change: (action: KeyAction | null) => void
  lights: Lights
}) {
  const choices = [['none', 'Nothing'], ...choicesFor(place.gesture), ['rule', 'Rule as text…']] as readonly (readonly [Choice | 'rule', string])[]
  return (
    <>
      <Field k="Action">
        <Select<Choice | 'rule'>
          label="Action"
          value={action?.kind ?? 'none'}
          choices={choices}
          pick={(kind) => (kind === 'rule' ? writeRule(place, name) : change(actionOf(kind, action)))}
        />
      </Field>
      {action && <LampsField action={action} change={change} lights={lights} />}
      {action && <Operands action={action} change={change} lights={lights} />}
      {action && place.gesture === 'double_press' && (
        <div class="hintbox">
          A single press of this key then waits for a possible second one. The time is on{' '}
          <a href={`#/input-devices/${place.short}/${place.instance}`}>Advanced</a>.
        </div>
      )}
      {rules.length > 0 && (
        <div class="hintbox">
          {rules.map((rule) => `«${rule}»`).join(', ')} in the <a href="#/rules">rules</a> start{rules.length === 1 ? 's' : ''} from
          this too{action ? ': both run' : ''}.
        </div>
      )}
    </>
  )
}

function DeedForm({ deed, asList, change, lights }: { deed: ButtonDeed; asList: boolean; change: (deed: ButtonDeed) => void; lights: Lights }) {
  const simple = asList ? null : simpleOf(deed)
  if (simple === null) return <DeedSteps deed={deed} change={change} lights={lights} />
  const put = (part: Partial<typeof simple>) => {
    const asksTheFirst = JSON.stringify(simple.ask) === JSON.stringify(simple.targets[0])
    const ask = part.targets && asksTheFirst ? part.targets[0] : simple.ask
    change(deedOf({ ...simple, ask, ...part }))
  }
  const text = (place: NonNullable<ButtonStep['target']>) => placeName(place, lights.names)
  return (
    <>
      <Field k="Lamps">
        <Places label="lamps" values={simple.targets} text={text} groups={lights.forTheButton} most={MAX_TARGETS} change={(targets) => targets.length > 0 && put({ targets })} />
      </Field>
      {simple.kind === 'toggle' && (
        <Field k="Ask if it is on" hint="The controller is not there to tell, so the button asks: if a lamp is on, it switches off, otherwise on.">
          <OnePlace label="Ask if it is on" value={simple.ask} text={text} groups={lights.forTheButton} none="Do not ask" pick={(ask) => put({ ask })} />
        </Field>
      )}
      {(simple.kind === 'toggle' || simple.kind === 'on') && <LevelChoice label="Turn on at" level={simple.level} change={(level) => put({ level })} />}
      {simple.kind === 'scene' && (
        <Field k="Scene">
          <ScenePick value={simple.scene} names={lights.names} pick={(scene) => put({ scene })} />
        </Field>
      )}
    </>
  )
}

function DeedSteps({ deed, change, lights }: { deed: ButtonDeed; change: (deed: ButtonDeed) => void; lights: Lights }) {
  const { condition } = deed
  const asked = condition.kind === 'lamp' ? condition.target : null
  const two = condition.kind !== 'always'
  const steps = (branch: 'lit' | 'dark') => (
    <Steps<ButtonStep> asMirek steps={deed[branch]} names={lights.names} groups={lights.forTheButton} change={(list) => change({ ...deed, [branch]: list })} />
  )
  return (
    <>
      <Field k="Ask if it is on" hint="With an answer the button picks one of two lists.">
        <OnePlace
          label="Ask if it is on"
          value={asked}
          text={(place) => placeName(place, lights.names)}
          groups={lights.forTheButton}
          none="Do not ask"
          pick={(target) => change(target ? { ...deed, condition: { kind: 'lamp', target } } : { ...deed, condition: { kind: 'always' }, dark: [] })}
        />
      </Field>
      {two && <div class="branch">If it is on</div>}
      {steps('lit')}
      {two && <div class="branch">If it is off</div>}
      {two && steps('dark')}
    </>
  )
}

function AloneForm({ gesture, draft, simpler, change, lights }: { gesture: string; draft: KeyDraft; simpler: boolean; change: (draft: KeyDraft) => void; lights: Lights }) {
  const [asList, setAsList] = useState(false)
  const choose = (choice: DeedChoice) => {
    setAsList(choice === 'commands')
    change({ ...draft, deed: deedFor(choice, draft.deed) })
  }
  const hint = simpler && draft.same ? 'The button cannot do that one itself, this is the closest.' : 'It follows the action. Change it here to do something else.'
  return (
    <>
      <Field k="Same as with the controller" hint={hint}>
        <span class="picks" role="group" aria-label="Same as with the controller">
          <button class={`selchip${draft.same ? ' on' : ''}`} aria-pressed={draft.same} onClick={() => change({ ...draft, same: true })}>
            yes
          </button>
          <button class={`selchip${draft.same ? '' : ' on'}`} aria-pressed={!draft.same} onClick={() => change({ ...draft, same: false })}>
            no
          </button>
        </span>
      </Field>
      {draft.same ? (
        <div class="empty">{deedText(draft.deed, lights.names)}{deedTargets(draft.deed, lights.names).map((name) => `, ${name}`).join('')}</div>
      ) : (
        <>
          <Field k="Action" hint="The button does it itself, only when the controller does not answer.">
            <Select label="Action" value={asList ? 'commands' : deedChoice(draft.deed)} choices={deedChoicesFor(gesture)} pick={choose} />
          </Field>
          {draft.deed && <DeedForm deed={draft.deed} asList={asList} change={(deed) => change({ ...draft, deed })} lights={lights} />}
        </>
      )}
    </>
  )
}

export async function stored(answer: Promise<KeyDetail | OperationAccepted>): Promise<boolean> {
  const got = await answer
  if ('operation_id' in got) return opCommitted(await trackOp('key', got))
  notify('key', 'succeeded', 'Saved')
  return true
}

function RuleTurn({ place, row, busy, run }: { place: KeyPlace; row: KeyRow; busy: boolean; run: (job: () => Promise<boolean>) => Promise<boolean> }) {
  const [asked, setAsked] = useState(false)
  const turn = async () => {
    const { rule_text } = await api.key(ADAPTER, place.short, place.instance, place.gesture)
    if (rule_text === null) {
      notify('Turn into a rule', 'failed', 'The language of rules has no exact text for this action.')
      return false
    }
    const { source, revision } = await api.rules()
    const saved = opCommitted(await trackOp('rules', await api.putRules(withRule(source, rule_text), revision)))
    return saved && (await stored(api.saveKey(ADAPTER, place.short, place.instance, place.gesture, ruleTurnBody(row))))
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

export function KeyEditor({
  place,
  title,
  shape,
  row,
  alone,
  ownPart,
  picked,
  lights,
  locked,
  showAlone,
  reload,
}: {
  place: KeyPlace
  title: string
  shape: readonly ('tap' | 'long')[]
  row: KeyRow | undefined
  alone: boolean
  ownPart: boolean
  picked: boolean
  lights: Lights
  locked: boolean
  showAlone: (alone: boolean) => void
  reload: () => Promise<unknown>
}) {
  const card = useRef<HTMLElement>(null)
  useEffect(() => void (picked && card.current?.scrollIntoView({ block: 'nearest' })), [picked])
  const [kept, setDraft] = useState<KeyDraft | null>(null)
  const [busy, setBusy] = useState(false)
  const draft = kept ?? draftOf(row)
  const unsaved = isUnsaved(draft, row)
  const problem = problemOf(draft.action) ?? (draft.same ? null : deedProblem(draft.deed))
  const run = async (job: () => Promise<boolean>) => {
    let done = false
    await mutateBusy('key', setBusy, async () => void (done = await job()))
    await reload()
    return done
  }
  const save = async () => {
    const send = (body: KeySaveBody) => stored(api.saveKey(ADAPTER, place.short, place.instance, place.gesture, body))
    if (await run(() => send(saveBody(draft, ownPart)))) setDraft(null)
  }
  const simpler = row?.without_controller?.simpler ?? false
  return (
    <aside class="card" ref={card}>
      <header>
        <h3>{alone ? `${title} · without the controller` : title}</h3>
        <span class="spacer" />
        <Shape shape={shape} />
      </header>
      <fieldset disabled={busy || locked}>
        {alone ? (
          <AloneForm gesture={place.gesture} draft={draft} simpler={simpler} change={setDraft} lights={lights} />
        ) : (
          <ActionForm place={place} name={title} action={draft.action} rules={row?.rules ?? []} change={(action) => setDraft({ ...draft, action })} lights={lights} />
        )}
      </fieldset>
      {!alone && ownPart && (
        <Field k="Without the controller" hint="What the button does itself then.">
          <button class="btn sm ghost" onClick={() => showAlone(true)}>
            {draft.same && !simpler ? 'The same' : deedText(draft.deed, lights.names)}
          </button>
        </Field>
      )}
      <div class="foot">
        {!alone && !unsaved && row?.action && <RuleTurn place={place} row={row} busy={busy || locked} run={run} />}
        {unsaved && <span class="lost">{problem ?? 'Not saved'}</span>}
        <span class="footacts">
          <button class="btn ghost" disabled={busy || !unsaved} onClick={() => setDraft(null)}>
            Cancel
          </button>
          <button class="btn primary" disabled={busy || locked || !unsaved || problem !== null} onClick={() => void save()}>
            {busy ? 'Saving…' : 'Save'}
          </button>
        </span>
      </div>
    </aside>
  )
}
