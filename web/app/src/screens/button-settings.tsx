import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonMode, ButtonRecord, ButtonSettings, InputButton, InputDeviceDetail, OperationAccepted } from '../api/types'
import { Card, TriSwitch } from '../components/ui'
import { ADAPTER, ago } from '../format'
import { RECONCILE_MS, useLive, usePoll } from '../hooks'
import { opCommitted, runOp } from '../toast'
import {
  type ButtonDraft,
  type ButtonFields,
  type HeldSettings,
  asksForAMode,
  bodyOf,
  changedOnTheButton,
  editButton,
  heldSettings,
  overTheNewSettings,
  owesEvents,
  pendingDraft,
  portChangeCost,
  recordOf,
  recordText,
  rulesOnKeys,
  unsavedButtonLine,
} from './button-form'
import { DeviceCard } from './button-place'
import { type PlaceChange, replaceBlock } from './button-place-view'
import {
  BUTTON_TYPES,
  MODES_WITHOUT_COMMANDS,
  MODE_CHOICES,
  PORT_MODE_CHOICES,
  hasKnob,
  modeAfterwards,
  modeBlock,
  modeCost,
  modeWork,
} from './button-view'
import { Row } from './input-rows'
import { keyCells, keysDoingLess } from './key-view'

function Picks<T extends string>({
  label,
  choices,
  value,
  disabled,
  blocked = () => null,
  pick,
}: {
  label: string
  choices: readonly (readonly [T, string])[]
  value: T | null
  disabled: boolean
  blocked?: (choice: T) => string | null
  pick: (choice: T) => void
}) {
  return (
    <span class="picks" role="group" aria-label={label}>
      {choices.map(([choice, text]) => (
        <button
          key={choice}
          class={`selchip${choice === value ? ' on' : ''}`}
          aria-pressed={choice === value}
          disabled={disabled || blocked(choice) !== null}
          title={blocked(choice) ?? undefined}
          onClick={() => pick(choice)}
        >
          {text}
        </button>
      ))}
    </span>
  )
}

const DIRECTIONS = [
  ['more', 'More'],
  ['less', 'Less'],
] as const

function RecordRows({
  record,
  disabled,
  edit,
}: {
  record: ButtonRecord
  disabled: boolean
  edit: (change: Partial<ButtonFields>) => void
}) {
  return (
    <>
      <Row controls k="Connected">
        <Picks
          label="Connected"
          choices={PORT_MODE_CHOICES}
          value={record.port_mode}
          disabled={disabled}
          pick={(port_mode) => edit({ port_mode })}
        />
      </Row>
      {hasKnob(record.port_mode) && (
        <Row controls k="Turning right">
          <Picks
            label="Turning right"
            choices={DIRECTIONS}
            value={record.encoder_reversed ? 'less' : 'more'}
            disabled={disabled}
            pick={(way) => edit({ encoder_reversed: way === 'less' })}
          />
        </Row>
      )}
      <Row controls k="Indicator LEDs" hint="On when the board has them.">
        <TriSwitch
          on={record.indicators_fitted}
          set={(indicators_fitted) => edit({ indicators_fitted })}
          disabled={disabled}
        />
      </Row>
    </>
  )
}

function PortChangeCost({ short }: { short: number }) {
  const { data } = usePoll(() => api.rulesJson(), RECONCILE_MS, [short])
  const rules = data?.rules ? rulesOnKeys(data.rules.rules, ADAPTER, short) : null
  return <div class="hintbox">{portChangeCost(rules)}</div>
}

function ModeAfterwards({
  mode,
  disabled,
  pick,
}: {
  mode: ButtonMode | null
  disabled: boolean
  pick: (mode: ButtonMode) => void
}) {
  return (
    <Row controls k="At a press the button" hint={modeAfterwards(mode)}>
      <Picks label="At a press the button then" choices={MODES_WITHOUT_COMMANDS} value={mode} disabled={disabled} pick={pick} />
    </Row>
  )
}

function BothVersions({ held, mine }: { held: ButtonRecord; mine: ButtonRecord }) {
  return (
    <div class="hintbox">
      The settings were changed on the button meanwhile, with a phone or by another controller. On the button:{' '}
      {recordText(held)}. Yours: {recordText(mine)}.
    </div>
  )
}

function ReadFoot({ held, read }: { held: ButtonSettings | null; read: () => void }) {
  return (
    <div class="foot">
      <span>{held?.read_at_ms ? `Read from the button ${ago(held.read_at_ms)}` : 'Never read'}</span>
      <span class="spacer" />
      <button class="btn sm" title="Read the settings from the button again" onClick={read}>
        Read again
      </button>
    </div>
  )
}

const readAgain = (short: number) => runOp('button settings', () => api.refreshButtonSettings(ADAPTER, short))

function EditFoot({
  draft,
  busy,
  blocked,
  cancel,
  save,
}: {
  draft: ButtonDraft
  busy: boolean
  blocked: boolean
  cancel: () => void
  save: () => void
}) {
  return (
    <div class="foot">
      <span>{busy ? 'Writing to the button…' : unsavedButtonLine(draft)}</span>
      <span class="footacts">
        <button class="btn ghost" disabled={busy} onClick={cancel}>
          Cancel
        </button>
        <button class="btn primary" disabled={busy || blocked} onClick={save}>
          {draft.edits.port_mode === undefined ? 'Save' : 'Change'}
        </button>
      </span>
    </div>
  )
}

function ChoiceFoot({ busy, theirs, mine }: { busy: boolean; theirs: () => void; mine: () => void }) {
  return (
    <div class="foot">
      <span class="footacts">
        <button class="btn ghost" disabled={busy} onClick={theirs}>
          Take the button's
        </button>
        <button class="btn" disabled={busy} onClick={mine}>
          Keep my edits
        </button>
      </span>
    </div>
  )
}

function EventsFoot({ busy, setUp }: { busy: boolean; setUp: () => void }) {
  return (
    <>
      <div class="hintbox">
        The settings are in force on the button, but not every key sends its events yet. No rule starts from such a key.
      </div>
      <div class="foot">
        <span class="footacts">
          <button class="btn primary" disabled={busy} onClick={setUp}>
            Set up events
          </button>
        </span>
      </div>
    </>
  )
}

function HeldRecord({
  short,
  read,
  held,
  instances,
  reload,
  silent,
  readFoot,
}: {
  short: number
  read: ButtonSettings
  held: HeldSettings
  instances: InputDeviceDetail['instances']
  reload: () => Promise<unknown>
  silent: boolean
  readFoot: preact.ComponentChildren
}) {
  const [kept, setDraft] = useState<ButtonDraft | null>(null)
  const [busy, setBusy] = useState(false)
  const [cutShort, setCutShort] = useState(false)
  const [picked, pickMode] = useState<ButtonMode | null>(null)
  const draft = pendingDraft(held, kept)
  const asked = draft !== null && asksForAMode(read, draft)
  const mode = asked ? picked : null
  const drop = () => {
    setDraft(null)
    pickMode(null)
  }
  const conflict = changedOnTheButton(held, draft)
  const mine = recordOf(held, draft)
  const run = async (title: string, job: () => Promise<OperationAccepted>) => {
    setBusy(true)
    const done = opCommitted(await runOp(title, job))
    await reload()
    setCutShort(!done)
    setBusy(false)
    return done
  }
  const save = async (wanted: ButtonDraft) => {
    if (await run('button settings', () => api.saveButtonSettings(ADAPTER, short, bodyOf(held, wanted, mode)))) drop()
  }
  const setUp = () => void run('set up events', () => api.setUpInputEvents(ADAPTER, short))
  return (
    <>
      <RecordRows
        record={mine}
        disabled={busy || silent || conflict}
        edit={(change) => setDraft(editButton(held, draft, change))}
      />
      {!draft && (owesEvents(cutShort, instances) ? <EventsFoot busy={busy || silent} setUp={setUp} /> : readFoot)}
      {draft && conflict && (
        <>
          <BothVersions held={held.settings} mine={mine} />
          <ChoiceFoot
            busy={busy}
            theirs={drop}
            mine={() => setDraft(overTheNewSettings(held, draft))}
          />
        </>
      )}
      {draft && !conflict && (
        <>
          {draft.edits.port_mode !== undefined && <PortChangeCost short={short} />}
          {asked && <ModeAfterwards mode={mode} disabled={busy || silent} pick={pickMode} />}
          <EditFoot
            draft={draft}
            busy={busy}
            blocked={silent || (asked && mode === null)}
            cancel={drop}
            save={() => void save(draft)}
          />
        </>
      )}
    </>
  )
}

function ButtonCard({
  short,
  instances,
  read,
  reload,
  silent,
}: {
  short: number
  instances: InputDeviceDetail['instances']
  read: ButtonSettings | null
  reload: () => Promise<unknown>
  silent: boolean
}) {
  const held = heldSettings(read)
  const foot = <ReadFoot held={read} read={() => void readAgain(short).then(reload)} />
  return (
    <Card title="Button">
      {read && held ? (
        <HeldRecord short={short} read={read} held={held} instances={instances} reload={reload} silent={silent} readFoot={foot} />
      ) : (
        <>
          <div class="empty">{read ? 'The settings of this button have not been read yet.' : 'Loading…'}</div>
          {foot}
        </>
      )}
    </Card>
  )
}

function ModeCost({
  short,
  instances,
  held,
  mode,
}: {
  short: number
  instances: InputDeviceDetail['instances']
  held: HeldSettings
  mode: ButtonMode
}) {
  const { data } = usePoll(() => api.keys(ADAPTER, short), RECONCILE_MS, [short])
  const rows = data?.keys ?? []
  const cells = keyCells(instances, held.settings.port_mode, rows)
  return <div class="hintbox">{modeCost(mode, keysDoingLess(rows, cells))}</div>
}

function ModeChoice({
  short,
  device,
  read,
  held,
  silent,
  reload,
}: {
  short: number
  device: InputDeviceDetail
  read: ButtonSettings
  held: HeldSettings
  silent: boolean
  reload: () => Promise<unknown>
}) {
  const [asked, ask] = useState<ButtonMode | null>(null)
  const [busy, setBusy] = useState(false)
  const wanted = asked === read.mode ? null : asked
  const change = async (mode: ButtonMode) => {
    setBusy(true)
    const body = { base_generation: held.generation, settings: held.settings, mode }
    const done = opCommitted(await runOp('button mode', () => api.saveButtonSettings(ADAPTER, short, body)))
    await reload()
    if (done) ask(null)
    setBusy(false)
  }
  return (
    <>
      <Row controls k="At a press the button" hint={modeWork(wanted ?? read.mode)}>
        <Picks
          label="At a press the button"
          choices={MODE_CHOICES}
          value={wanted ?? read.mode}
          disabled={busy || silent || device.redundancy_peer}
          blocked={(mode) => modeBlock(mode, read)}
          pick={ask}
        />
      </Row>
      {wanted && (
        <>
          <ModeCost short={short} instances={device.instances} held={held} mode={wanted} />
          <div class="foot">
            <span>{busy ? 'Writing to the button…' : 'Not saved'}</span>
            <span class="footacts">
              <button class="btn ghost" disabled={busy} onClick={() => ask(null)}>
                Cancel
              </button>
              <button class="btn primary" disabled={busy || silent} onClick={() => void change(wanted)}>
                Change
              </button>
            </span>
          </div>
        </>
      )}
    </>
  )
}

function WithoutControllerCard({
  short,
  device,
  read,
  silent,
  reload,
}: {
  short: number
  device: InputDeviceDetail
  read: ButtonSettings | null
  silent: boolean
  reload: () => Promise<unknown>
}) {
  const held = heldSettings(read)
  const group = held?.settings.controllers_group ?? null
  return (
    <Card title="Without the controller">
      {read && held ? (
        <>
          <ModeChoice short={short} device={device} read={read} held={held} silent={silent} reload={reload} />
          {read.mode === 'spare' && (
            <Row
              controls
              k="Whom it asks"
              hint="The controllers, both of a pair. Never the lamps while a controller answers."
            >
              {group === null ? <span class="faint">no group yet</span> : `Device group ${group}`}
            </Row>
          )}
        </>
      ) : (
        <div class="empty">{read ? 'The settings of this button have not been read yet.' : 'Loading…'}</div>
      )}
    </Card>
  )
}

export function ButtonSettingsTab({
  short,
  device,
  button,
  reload,
}: {
  short: number
  device: InputDeviceDetail
  button: InputButton | undefined
  reload: () => void
}) {
  const { data, reload: reloadSettings } = useLive(() => api.buttonSettings(ADAPTER, short), ['input'], {
    deps: [short],
    onEvent: (event) => !BUTTON_TYPES.has(event.type),
  })
  useEffect(() => void api.refreshButtonSettings(ADAPTER, short).catch(() => undefined), [short])
  const [asked, ask] = useState<PlaceChange | null>(null)
  const silent = button?.presence.link === 'not_answering'
  const settingsRead = heldSettings(data ?? null) !== null
  const reloadAll = () => Promise.all([reloadSettings(), reload()])
  return (
    <>
      {silent && (
        <div class="warnbar">
          The button does not answer{device.last_seen_ms !== null ? `, last heard ${ago(device.last_seen_ms)}` : ''}. Its
          settings can be changed when it answers again.
          {replaceBlock(button, settingsRead) === null && (
            <>
              {' '}
              If it is dead,{' '}
              <button class="btn sm" onClick={() => ask('replace')}>
                replace it…
              </button>
            </>
          )}
        </div>
      )}
      <div class="cols">
        <div class="stack">
          <ButtonCard
            key={short}
            short={short}
            instances={device.instances}
            read={data ?? null}
            reload={reloadAll}
            silent={silent}
          />
          <DeviceCard
            short={short}
            device={device}
            button={button}
            settingsRead={settingsRead}
            asked={asked}
            ask={ask}
            reload={reloadAll}
          />
        </div>
        <WithoutControllerCard short={short} device={device} read={data ?? null} silent={silent} reload={reloadAll} />
      </div>
    </>
  )
}
