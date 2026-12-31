import type { ComponentChildren } from 'preact'
import { useMemo, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonMode, InputButton, InputDeviceDetail, KeyIndicator, KeyRow, KeyTarget } from '../api/types'
import type { WsEvent } from '../api/ws'
import { ADAPTER } from '../format'
import { useLive } from '../hooks'
import type { InputFeedPayload } from '../rule-feed'
import { mutate } from '../toast'
import { ReadAgain, useButtonReading } from './button-reading'
import { type Reading, readingLine, wasNotRead } from './button-reads'
import { KeyEditor, stored } from './key-editor'
import { drafted, draftOf, isUnsaved, saveBody } from './key-form'
import { IndicatorBar, IndicatorCard } from './key-indicator'
import { hasNoLeds, indicatorOf } from './key-indicator-view'
import { type Planned, overlaid } from './key-layouts'
import { type Lights, useLights } from './key-names'
import {
  FOLLOWS_ONCE_SAVED,
  type Gesture,
  type KeyCell,
  type KeyDraft,
  MAY_NOT_ACT,
  aloneSummary,
  deedTargets,
  followsOnceSaved,
  hasWork,
  isLastCommand,
  keyCells,
  linePlight,
  onlyAlone,
  ownRows,
  masterCalled,
  roomCalled,
  rowOf,
  standInText,
  rulesText,
  targetName,
  targetsText,
  workText,
} from './key-view'
import { useLeaveGuard } from './leave-guard'
import { NewButton } from './new-button'

const KEY_EVENTS: ReadonlySet<string> = new Set([
  'InputDeviceChangedEvent',
  'KeyActionsChangedEvent',
  'KeyIndicatorChangedEvent',
  'RulesChangedEvent',
  'DropNotice',
])
const VIEWS = [
  [false, 'With the controller'],
  [true, 'Without it'],
] as const

interface Picked {
  instance: number
  gesture: string
}

interface Heard {
  instance: number
  event: string
}

function heardKey(event: WsEvent, short: number): Heard | null {
  const { short_address, instance_number, event: gesture } = (event.payload ?? {}) as InputFeedPayload
  if (event.type !== 'DaliInputEventObservedEvent' || short_address !== short || instance_number == null) return null
  return gesture ? { instance: instance_number, event: gesture } : null
}

export function Shape({ shape }: { shape: readonly ('tap' | 'long')[] }) {
  return (
    <span class="g" aria-hidden="true">
      {shape.map((press, index) => (
        <i key={index} class={press === 'long' ? 'long' : undefined} />
      ))}
    </span>
  )
}

function Lit({ name, lit }: { name: string; lit: boolean | null }) {
  return (
    <span class={lit === null ? undefined : `lamp ${lit ? 'on' : 'off'}`}>
      {name}
      {lit !== null && <span class="vh">{lit ? ', on' : ', off'}</span>}
    </span>
  )
}

export function LampName({ target, lights }: { target: KeyTarget; lights: Lights }) {
  return <Lit name={targetName(target, lights.names)} lit={lights.isLit(target)} />
}

function Plight({ row, alone }: { row: KeyRow; alone: boolean }) {
  return (
    <>
      {linePlight(row, alone).map((text) => (
        <span key={text} class="lost">
          {text}
        </span>
      ))}
    </>
  )
}

function WithController({ label, named, row, lights }: { label: string; named: boolean; row: KeyRow; lights: Lights }) {
  const { room, master, rules } = row
  const action = room || master ? null : row.action
  const plain = action !== null && 'targets' in action ? action.targets : null
  const title = hasWork(row) ? workText(row, lights.names) : rulesText(rules)
  return (
    <>
      <span class="n">{title || label}</span>
      <span class="t">
        {named && title && <span>{label}</span>}
        {onlyAlone(row) && <span>only without the controller</span>}
        {room && <Lit name={roomCalled(room.room_id, lights.names)} lit={room.room_id === null ? null : lights.isRoomLit(room.room_id)} />}
        {master && <Lit name={masterCalled(master.master_id, lights.names)} lit={lights.isMasterLit(master.master_id)} />}
        {plain?.map((target) => <LampName key={JSON.stringify(target)} target={target} lights={lights} />)}
        {action && plain === null && targetsText(action, lights.names).map((name) => <span key={name}>{name}</span>)}
        {hasWork(row) && rules.map((rule) => <span key={rule}>«{rule}»</span>)}
        {rules.length > 0 && <span class="badge">rule as text</span>}
        <Plight row={row} alone={false} />
      </span>
    </>
  )
}

function WithoutIt({ label, row, follows, lights }: { label: string | null; row: KeyRow; follows: boolean; lights: Lights }) {
  const alone = row.without_controller
  if (follows) return <span class="n">{FOLLOWS_ONCE_SAVED}</span>
  const wider = alone?.same && alone.action !== null && row.action?.kind === 'turn_temperature'
  const differs = alone && !wider && (!alone.same || alone.simpler || alone.action === null)
  const instead = hasWork(row) ? workText(row, lights.names) : rulesText(row.rules)
  return (
    <>
      <span class="n">{standInText(row, lights.names)}</span>
      <span class="t">
        {label && <span>{label}</span>}
        {deedTargets(alone?.action ?? null, lights.names).map((name) => (
          <span key={name}>{name}</span>
        ))}
        {wider && <span>to the limits of each lamp</span>}
        {differs && instead && <span class={alone.action === null ? 'lost' : undefined}>instead of {instead}</span>}
        <Plight row={row} alone />
      </span>
    </>
  )
}

function KeyLine({
  cell,
  gesture: [, label, shape],
  row,
  alone,
  on,
  unsaved,
  follows,
  lights,
  pick,
}: {
  cell: KeyCell
  gesture: Gesture
  row: KeyRow | undefined
  alone: boolean
  on: boolean
  unsaved: boolean
  follows: boolean
  lights: Lights
  pick: () => void
}) {
  const empty = row === undefined || (!hasWork(row) && row.rules.length === 0 && !onlyAlone(row))
  const look = [on && 'on', empty && 'none', unsaved && 'draft', cell.knob && 'one'].filter(Boolean).map((one) => ` ${one}`)
  return (
    <button class={`krow${look.join('')}`} aria-current={on ? 'true' : undefined} onClick={pick}>
      {!cell.knob && <Shape shape={shape} />}
      <span>
        <span class="vh">{`${cell.title}, ${empty ? '' : `${label}: `}`}</span>
        {empty && <span class="n">{label}</span>}
        {!empty && alone && <WithoutIt label={cell.knob ? label : null} row={row} follows={follows} lights={lights} />}
        {!empty && !alone && <WithController label={label} named={cell.knob} row={row} lights={lights} />}
      </span>
    </button>
  )
}

function KeyGrid({
  cells,
  indicators,
  rows,
  plan,
  draft,
  alone,
  picked,
  heard,
  lights,
  pick,
}: {
  cells: KeyCell[]
  indicators: readonly KeyIndicator[]
  rows: readonly KeyRow[]
  plan: readonly Planned[]
  draft: { at: Picked; follows: boolean } | null
  alone: boolean
  picked: Picked | null
  heard: Heard | null
  lights: Lights
  pick: (picked: Picked) => void
}) {
  const drafts = (instance: number, gesture: string) => draft?.at.instance === instance && draft.at.gesture === gesture
  const planned = (instance: number, gesture: string): Planned | undefined => plan.find((row) => row.instance === instance && row.gesture === gesture)
  const lines = (cell: KeyCell) =>
    cell.gestures.map((gesture) => (
      <KeyLine
        key={gesture[0]}
        cell={cell}
        gesture={gesture}
        row={rowOf(rows, cell.instance, gesture[0])}
        alone={alone}
        on={picked?.instance === cell.instance && picked.gesture === gesture[0]}
        unsaved={drafts(cell.instance, gesture[0]) || planned(cell.instance, gesture[0]) !== undefined}
        follows={(drafts(cell.instance, gesture[0]) && draft?.follows === true) || planned(cell.instance, gesture[0])?.follows === true}
        lights={lights}
        pick={() => pick({ instance: cell.instance, gesture: gesture[0] })}
      />
    ))
  const title = (cell: KeyCell) => (
    <h4>
      <span class="ledname">
        {cell.title}
        {indicatorOf(indicators, cell.instance) && <IndicatorBar lit={indicatorOf(indicators, cell.instance)?.lit ?? null} />}
      </span>
      {heard?.instance === cell.instance && <span class="last">{heard.event.replaceAll('_', ' ')}</span>}
    </h4>
  )
  return (
    <div class="keys">
      {cells.map((cell) =>
        cell.knob ? (
          <section class="kcell wide" key={cell.instance}>
            <div class="dial" />
            <div>
              {title(cell)}
              {lines(cell)}
            </div>
          </section>
        ) : (
          <section class="kcell" key={cell.instance}>
            {title(cell)}
            {lines(cell)}
          </section>
        ),
      )}
    </div>
  )
}

function ViewPick({ alone, show }: { alone: boolean; show: (alone: boolean) => void }) {
  return (
    <span class="picks" role="group" aria-label="Show">
      {VIEWS.map(([view, text]) => (
        <button key={text} class={`selchip${view === alone ? ' on' : ''}`} aria-pressed={view === alone} onClick={() => show(view)}>
          {text}
        </button>
      ))}
    </span>
  )
}

function Hint({
  short,
  own,
  read,
  works,
  alone,
  rows,
  show,
}: {
  short: number
  own: boolean
  read: boolean
  works: ButtonMode | null
  alone: boolean
  rows: readonly KeyRow[]
  show: () => void
}) {
  if (!own)
    return (
      <p class="hint">
        Press a button on the wall to find it here. A standard button only sends events: without the controller it does
        nothing.
      </p>
    )
  if (!read) return <p class="hint w">The settings of this button have not been read yet: its keys can be set after that.</p>
  if (works === 'events_only')
    return (
      <p class="hint w">
        {MAY_NOT_ACT} It can be allowed to on <a href={`#/input-devices/${short}/settings`}>Settings</a>.
      </p>
    )
  if (alone)
    return (
      <p class="hint">
        The button does this itself at a press the controller does not answer. The next answered press is the
        controller's again.
      </p>
    )
  const { text, warns } = aloneSummary(rows)
  return (
    <p class={`hint${warns ? ' w' : ''}`}>
      {text}
      {warns && (
        <button class="btn sm ghost" onClick={show}>
          Show
        </button>
      )}
    </p>
  )
}

function NotRead({ readAt, ...asked }: { readAt: number | null; button: InputButton | undefined; reading: Reading; read: () => void }) {
  if (wasNotRead(asked.reading, readAt) === null) return null
  return (
    <p class="hint w" role="status">
      {readingLine(asked.reading, readAt)} <ReadAgain title="Read the settings from the button again" {...asked} />
    </p>
  )
}

function ItselfHint({ short }: { short: number }) {
  return (
    <p class="hint">
      The button sends these commands itself, always, and sends no events: a press does not show here. This is chosen on{' '}
      <a href={`#/input-devices/${short}/settings`}>Settings</a>.
    </p>
  )
}

export function KeysTab({
  short,
  device,
  button,
}: {
  short: number
  device: InputDeviceDetail
  button: InputButton | undefined
}) {
  const own = device.product === 'db4b'
  const [heard, setHeard] = useState<Heard | null>(null)
  const { data, error, reload } = useLive(() => api.keys(ADAPTER, short), ['input', 'rules'], {
    deps: [short],
    onEvent: (event) => {
      const pressed = heardKey(event, short)
      if (pressed) setHeard(pressed)
      return !KEY_EVENTS.has(event.type)
    },
  })
  const settings = useLive(() => (own ? api.buttonSettings(ADAPTER, short) : Promise.resolve(null)), ['input'], {
    deps: [short, own],
    onEvent: (event) => !KEY_EVENTS.has(event.type),
  })
  const asked = useButtonReading(short, own ? button : undefined, () => api.refreshButtonSettings(ADAPTER, short), settings.reload)
  if (!data) return <div class="empty">{error === null ? 'Loading…' : `Could not load the keys: ${error}`}</div>
  const read = !own || settings.data?.settings != null
  const works = settings.data?.mode ?? null
  const itself = works === 'autonomous'
  return (
    <KeysWork
      key={`${short}/${itself}`}
      short={short}
      device={device}
      button={button}
      itself={itself}
      works={works}
      group={itself ? null : (settings.data?.settings?.controllers_group ?? button?.presence.controllers_group ?? null)}
      commands={settings.data?.settings?.actions.length ?? 0}
      all={data.keys}
      indicators={itself ? [] : data.indicators}
      fitted={settings.data?.settings?.indicators_fitted ?? null}
      read={read}
      heard={heard}
      reload={() => Promise.all([reload(), settings.reload()])}
      notRead={
        own && <NotRead readAt={settings.data?.read_at_ms ?? null} button={button} {...asked} />
      }
    />
  )
}

function useKeyWork(held: readonly KeyRow[], titleAt: (at: Picked) => string) {
  const [kept, keep] = useState<{ at: Picked; draft: KeyDraft } | null>(null)
  const [plan, propose] = useState<readonly Planned[]>([])
  const row = kept ? rowOf(held, kept.at.instance, kept.at.gesture) : undefined
  const draft = kept !== null && isUnsaved(kept.draft, row) ? kept : null
  const unsaved = draft ? titleAt(draft.at) : plan.length > 0 ? 'The new layout' : null
  const dropped = useRef(false)
  const [leave, bar] = useLeaveGuard(unsaved, () => {
    dropped.current = true
    keep(null)
    propose([])
  })
  const shown = draft ? { at: draft.at, follows: followsOnceSaved(draft.draft, row) } : null
  return { draft, keep, dropped, plan, propose, leave, bar, shown, rows: draft ? drafted(held, draft.at, draft.draft) : overlaid(held, plan) }
}

function KeysWork({
  short,
  device,
  button,
  itself,
  works,
  group,
  commands,
  all,
  indicators,
  fitted,
  read,
  heard,
  reload,
  notRead,
}: {
  short: number
  device: InputDeviceDetail
  button: InputButton | undefined
  itself: boolean
  works: ButtonMode | null
  group: number | null
  commands: number
  all: readonly KeyRow[]
  indicators: readonly KeyIndicator[]
  fitted: boolean | null
  read: boolean
  heard: Heard | null
  reload: () => Promise<unknown>
  notRead: ComponentChildren
}) {
  const mode = button?.port_mode ?? null
  const own = device.product === 'db4b'
  const lights = useLights()
  const held = useMemo(() => (itself ? ownRows(all) : all), [itself, all])
  const [alone, setAlone] = useState(itself)
  const [picked, setPicked] = useState<Picked | null>(null)
  const [busy, setBusy] = useState(false)
  const cellsOf = (rows: readonly KeyRow[]) => keyCells(device.instances, own ? mode : undefined, rows)
  const at = ({ instance, gesture }: Picked) => {
    const cell = cellsOf(held).find((one) => one.instance === instance)
    const found = cell?.gestures.find(([name]) => name === gesture)
    return cell && found ? { cell, gesture: found, title: `${cell.title} · ${found[1]}` } : null
  }
  const { draft, keep, dropped, plan, propose, leave, bar, shown, rows } = useKeyWork(held, (key) => at(key)?.title ?? 'The key')
  const cells = cellsOf(rows)
  const locked = button?.presence.link === 'not_answering' || device.redundancy_peer || !read
  const isNew = own && !itself && mode === 'four_keys' && !locked && (plan.length > 0 || (held.length === 0 && picked === null))
  const saveThePlan = async () => {
    setBusy(true)
    dropped.current = false
    await mutate('keys', async () => {
      for (let left = plan; left.length > 0; propose(left)) {
        const [{ instance, gesture }] = left
        if (!(await stored(api.saveKey(ADAPTER, short, instance, gesture, saveBody(draftOf(left[0]), true))))) break
        if (dropped.current) break
        left = left.slice(1)
      }
    })
    await reload()
    setBusy(false)
  }
  if (cells.length === 0) return <div class="empty">This device has no keys.</div>
  const now = isNew ? null : (picked ?? { instance: cells[0].instance, gesture: cells[0].gestures[0][0] })
  const open = now && at(now)
  const row = now ? rowOf(held, now.instance, now.gesture) : undefined
  return (
    <div class="cols">
      <div>
        <div class="card">
          <header>
            <h3>{own ? 'Keys' : 'Buttons'}</h3>
            <span class="spacer" />
            {own && !itself && <ViewPick alone={alone} show={setAlone} />}
          </header>
          <KeyGrid
            cells={cells}
            indicators={indicators}
            rows={rows}
            plan={plan}
            draft={shown}
            alone={alone}
            picked={now}
            heard={heard}
            lights={lights}
            pick={(key) => leave(() => setPicked(key))}
          />
        </div>
        {itself ? (
          <ItselfHint short={short} />
        ) : (
          <Hint short={short} own={own} read={read} works={works} alone={alone} rows={plan.length > 0 ? rows : held} show={() => setAlone(true)} />
        )}
        {notRead}
      </div>
      {isNew && <NewButton short={short} lights={lights} plan={plan} busy={busy} propose={propose} save={() => void saveThePlan()} />}
      {now && open && (
        <div class="stack">
          <KeyEditor
            key={`${now.instance}/${now.gesture}`}
            place={{ short, ...now }}
            title={open.title}
            shape={open.gesture[2]}
            row={row}
            alone={alone}
            group={group}
            silent={works === 'events_only'}
            ownPart={own}
            itself={itself ? { held: rowOf(all, now.instance, now.gesture), last: isLastCommand(commands, row) } : null}
            picked={picked !== null}
            lights={lights}
            locked={locked}
            work={{ draft: draft?.draft ?? null, setDraft: (next) => keep(next && { at: now, draft: next }), busy, setBusy, leave }}
            showAlone={setAlone}
            reload={reload}
          />
          {!alone && !open.cell.knob && (own || !hasNoLeds(device, now.instance)) && (
            <IndicatorCard
              key={now.instance}
              place={{ short, instance: now.instance }}
              title={open.cell.title}
              held={indicatorOf(indicators, now.instance)}
              rows={held}
              fitted={fitted ?? !hasNoLeds(device, now.instance)}
              locked={locked}
              lights={lights}
              reload={reload}
            />
          )}
        </div>
      )}
      {bar}
    </div>
  )
}
