import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputButton, InputDeviceDetail, KeyRow } from '../api/types'
import type { WsEvent } from '../api/ws'
import { ADAPTER } from '../format'
import { useLive } from '../hooks'
import type { InputFeedPayload } from '../rule-feed'
import { hasKnob } from './button-view'
import { KeyEditor } from './key-editor'
import { type Lights, useLights } from './key-names'
import {
  type Gesture,
  type KeyCell,
  actionText,
  aloneSummary,
  deedTargets,
  deedText,
  keyCells,
  rowOf,
  targetName,
  targetsText,
} from './key-view'

const KEY_EVENTS: ReadonlySet<string> = new Set(['InputDeviceChangedEvent', 'KeyActionsChangedEvent', 'DropNotice'])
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

function WithController({ row, lights }: { row: KeyRow | undefined; lights: Lights }) {
  const action = row?.action ?? null
  const plain = action !== null && 'targets' in action ? action.targets : null
  return (
    <>
      {action && <span class="n">{actionText(action, lights.names)}</span>}
      {action === null && <span class="n">{row?.rules.map((rule) => `«${rule}»`).join(', ')}</span>}
      <span class="t">
        {plain?.map((target) => (
          <span key={JSON.stringify(target)} class={`lamp${lights.isOn(target) ? ' on' : ''}`}>
            {targetName(target, lights.names)}
          </span>
        ))}
        {action && plain === null && targetsText(action, lights.names).map((name) => <span key={name}>{name}</span>)}
        {action && row?.rules.map((rule) => <span key={rule}>«{rule}»</span>)}
        {row !== undefined && row.rules.length > 0 && <span class="badge">rule as text</span>}
        {action && !row?.events_ready && <span class="lost">events are not set up</span>}
      </span>
    </>
  )
}

function WithoutIt({ row, lights }: { row: KeyRow | undefined; lights: Lights }) {
  const alone = row?.without_controller
  const differs = alone && (!alone.same || alone.simpler)
  const instead = row?.action ? actionText(row.action, lights.names) : row?.rules.map((rule) => `«${rule}»`).join(', ')
  return (
    <>
      <span class="n">{deedText(alone?.action ?? null, lights.names)}</span>
      <span class="t">
        {deedTargets(alone?.action ?? null, lights.names).map((name) => (
          <span key={name}>{name}</span>
        ))}
        {differs && instead && <span class={alone.action === null ? 'lost' : undefined}>instead of {instead}</span>}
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
  lights,
  pick,
}: {
  cell: KeyCell
  gesture: Gesture
  row: KeyRow | undefined
  alone: boolean
  on: boolean
  lights: Lights
  pick: () => void
}) {
  const empty = row === undefined
  return (
    <button class={`krow${on ? ' on' : ''}${empty ? ' none' : ''}`} aria-current={on ? 'true' : undefined} onClick={pick}>
      <Shape shape={shape} />
      <span>
        <span class="vh">{`${cell.title}, ${empty ? '' : `${label}: `}`}</span>
        {empty && <span class="n">{label}</span>}
        {!empty && (alone ? <WithoutIt row={row} lights={lights} /> : <WithController row={row} lights={lights} />)}
      </span>
    </button>
  )
}

function KnobCell({ short }: { short: number }) {
  return (
    <section class="kcell wide">
      <div class="dial" />
      <div>
        <h4>
          <span>Knob</span>
        </h4>
        <p class="hint">
          The knob reports its position: use it in a rule, or give its turning a task in the button's own record. The
          address of the position is on <a href={`#/input-devices/${short}/0`}>Advanced</a>.
        </p>
      </div>
    </section>
  )
}

function KeyGrid({
  cells,
  rows,
  alone,
  picked,
  heard,
  lights,
  pick,
  knob,
}: {
  cells: KeyCell[]
  rows: readonly KeyRow[]
  alone: boolean
  picked: Picked | null
  heard: Heard | null
  lights: Lights
  pick: (picked: Picked) => void
  knob: preact.ComponentChildren
}) {
  return (
    <div class="keys">
      {knob}
      {cells.map((cell) => (
        <section class="kcell" key={cell.instance}>
          <h4>
            <span>{cell.title}</span>
            {heard?.instance === cell.instance && <span class="last">{heard.event.replaceAll('_', ' ')}</span>}
          </h4>
          {cell.gestures.map((gesture) => (
            <KeyLine
              key={gesture[0]}
              cell={cell}
              gesture={gesture}
              row={rowOf(rows, cell.instance, gesture[0])}
              alone={alone}
              on={picked?.instance === cell.instance && picked.gesture === gesture[0]}
              lights={lights}
              pick={() => pick({ instance: cell.instance, gesture: gesture[0] })}
            />
          ))}
        </section>
      ))}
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

function Hint({ own, read, alone, rows, show }: { own: boolean; read: boolean; alone: boolean; rows: readonly KeyRow[]; show: () => void }) {
  if (!own)
    return (
      <p class="hint">
        Press a button on the wall to find it here. A standard button only sends events: without the controller it does
        nothing.
      </p>
    )
  if (!read) return <p class="hint w">The settings of this button have not been read yet: its keys can be set after that.</p>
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

export function KeysTab({
  short,
  device,
  button,
}: {
  short: number
  device: InputDeviceDetail
  button: InputButton | undefined
}) {
  const mode = button?.port_mode ?? null
  const silent = button?.presence.link === 'not_answering'
  const own = device.product === 'db4b'
  const [heard, setHeard] = useState<Heard | null>(null)
  const { data, reload } = useLive(() => api.keys(ADAPTER, short), ['input'], {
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
  const read = settings.data?.settings != null
  useEffect(() => void (own && api.refreshButtonSettings(ADAPTER, short).catch(() => undefined)), [short, own])
  const lights = useLights()
  const [alone, setAlone] = useState(false)
  const [picked, setPicked] = useState<Picked | null>(null)
  if (!data) return <div class="empty">Loading…</div>
  const cells = keyCells(device.instances, own ? mode : undefined, data.keys)
  const first = cells[0] && { instance: cells[0].instance, gesture: cells[0].gestures[0][0] }
  const now = picked ?? first ?? null
  const cell = cells.find((one) => one.instance === now?.instance)
  const gesture = cell?.gestures.find(([name]) => name === now?.gesture)
  if (!cell || !gesture) return <div class="empty">This device has no keys.</div>
  return (
    <div class="cols">
      <div>
        <div class="card">
          <header>
            <h3>{own ? 'Keys' : 'Buttons'}</h3>
            <span class="spacer" />
            {own && <ViewPick alone={alone} show={setAlone} />}
          </header>
          <KeyGrid
            cells={cells}
            rows={data.keys}
            alone={alone}
            picked={now}
            heard={heard}
            lights={lights}
            pick={setPicked}
            knob={own && hasKnob(mode) ? <KnobCell short={short} /> : null}
          />
        </div>
        <Hint own={own} read={read} alone={alone} rows={data.keys} show={() => setAlone(true)} />
      </div>
      <KeyEditor
        key={`${cell.instance}/${gesture[0]}`}
        place={{ short, instance: cell.instance, gesture: gesture[0] }}
        title={`${cell.title} · ${gesture[1]}`}
        shape={gesture[2]}
        row={rowOf(data.keys, cell.instance, gesture[0])}
        alone={alone}
        ownPart={own}
        picked={picked !== null}
        lights={lights}
        locked={silent || device.redundancy_peer || (own && !read)}
        showAlone={setAlone}
        reload={reload}
      />
    </div>
  )
}
