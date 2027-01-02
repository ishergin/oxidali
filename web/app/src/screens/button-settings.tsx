import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonMode, ButtonRecord, ButtonSettings, InputButton, InputDeviceDetail, OperationAccepted } from '../api/types'
import { Notice } from '../components/notice'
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
  knobParts,
  overTheNewSettings,
  owesEvents,
  pendingDraft,
  portChangeCost,
  recordOf,
  recordText,
  rulesOnKeys,
  unsavedButtonLine,
} from './button-form'
import { BrightnessRows } from './button-brightness'
import { DeviceCard } from './button-place'
import { type PlaceChange, replaceBlock } from './button-place-view'
import { ReadFoot, useButtonReading } from './button-reading'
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
import { useLeaveGuard } from './leave-guard'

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
  return <Notice tone="note">{portChangeCost(rules)}</Notice>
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
    <Row below k="At a press the button" hint={modeAfterwards(mode)}>
      <Picks label="At a press the button then" choices={MODES_WITHOUT_COMMANDS} value={mode} disabled={disabled} pick={pick} />
    </Row>
  )
}

function BothVersions({ held, mine }: { held: ButtonRecord; mine: ButtonRecord }) {
  return (
    <Notice tone="note">
      The settings were changed on the button meanwhile, with a phone or by another controller. On the button:{' '}
      {recordText(held)}. Yours: {recordText(mine)}.
    </Notice>
  )
}

type TellUnsaved = (what: string | null) => void

function useUnsaved(what: string | null, tell: TellUnsaved) {
  useEffect(() => {
    tell(what)
    return () => tell(null)
  }, [what])
}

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
      <Notice tone="note">
        The settings are in force on the button, but not every key sends its events yet. No rule starts from such a key.
      </Notice>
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
  unsaved,
}: {
  short: number
  read: ButtonSettings
  held: HeldSettings
  instances: InputDeviceDetail['instances']
  reload: () => Promise<unknown>
  silent: boolean
  readFoot: preact.ComponentChildren
  unsaved: TellUnsaved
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
  const parts = knobParts(held.settings, mine)
  useUnsaved(busy ? null : draft && 'The new setup of the button', unsaved)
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
      {held.settings.indicators_fitted && <BrightnessRows short={short} instances={instances} disabled={busy || silent || draft !== null} reload={reload} />}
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
          {parts !== null && <Notice tone="note">{parts}</Notice>}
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

function notShown(read: ButtonSettings | null, error: string | null): string {
  if (read !== null) return 'The settings of this button have not been read yet.'
  return error === null ? 'Loading…' : `Could not load the settings: ${error}`
}

function ButtonCard({
  short,
  instances,
  read,
  error,
  reload,
  silent,
  foot,
  unsaved,
}: {
  short: number
  instances: InputDeviceDetail['instances']
  read: ButtonSettings | null
  error: string | null
  reload: () => Promise<unknown>
  silent: boolean
  foot: preact.ComponentChildren
  unsaved: TellUnsaved
}) {
  const held = heldSettings(read)
  return (
    <Card title="Button">
      {read && held ? (
        <HeldRecord
          short={short}
          read={read}
          held={held}
          instances={instances}
          reload={reload}
          silent={silent}
          readFoot={foot}
          unsaved={unsaved}
        />
      ) : (
        <>
          <div class="empty">{notShown(read, error)}</div>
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
  return <Notice tone="note">{modeCost(mode, keysDoingLess(rows, cells))}</Notice>
}

function ModeChoice({
  short,
  device,
  read,
  held,
  silent,
  reload,
  unsaved,
}: {
  short: number
  device: InputDeviceDetail
  read: ButtonSettings
  held: HeldSettings
  silent: boolean
  reload: () => Promise<unknown>
  unsaved: TellUnsaved
}) {
  const [asked, ask] = useState<ButtonMode | null>(null)
  const [busy, setBusy] = useState(false)
  const wanted = asked === read.mode ? null : asked
  useUnsaved(busy ? null : wanted && 'The new way the button works', unsaved)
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
      <Row below k="At a press the button" hint={modeWork(wanted ?? read.mode)}>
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
  error,
  silent,
  reload,
  unsaved,
}: {
  short: number
  device: InputDeviceDetail
  read: ButtonSettings | null
  error: string | null
  silent: boolean
  reload: () => Promise<unknown>
  unsaved: TellUnsaved
}) {
  const held = heldSettings(read)
  const group = held?.settings.controllers_group ?? null
  return (
    <Card title="Without the controller">
      {read && held ? (
        <>
          <ModeChoice short={short} device={device} read={read} held={held} silent={silent} reload={reload} unsaved={unsaved} />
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
        <div class="empty">{notShown(read, error)}</div>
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
  const { data, error, reload: reloadSettings } = useLive(() => api.buttonSettings(ADAPTER, short), ['input'], {
    deps: [short],
    onEvent: (event) => !BUTTON_TYPES.has(event.type),
  })
  const [asked, ask] = useState<PlaceChange | null>(null)
  const silent = button?.presence.link === 'not_answering'
  const settingsRead = heldSettings(data ?? null) !== null
  const reloadAll = () => Promise.all([reloadSettings(), reload()])
  const asking = useButtonReading(short, button, () => api.refreshButtonSettings(ADAPTER, short), reloadAll)
  const [newSetup, tellSetup] = useState<string | null>(null)
  const [newMode, tellMode] = useState<string | null>(null)
  const unsaved = newSetup && newMode ? 'What you changed here' : (newSetup ?? newMode)
  const [, leaveBar] = useLeaveGuard(unsaved, () => undefined)
  const foot = (
    <ReadFoot readAt={data?.read_at_ms ?? null} button={button} title="Read the settings from the button again" {...asking} />
  )
  return (
    <>
      {silent && (
        <Notice tone="warning">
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
        </Notice>
      )}
      <div class="cols">
        <div class="stack">
          <ButtonCard
            key={short}
            short={short}
            instances={device.instances}
            read={data ?? null}
            error={error}
            reload={reloadAll}
            silent={silent}
            foot={foot}
            unsaved={tellSetup}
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
        <WithoutControllerCard
          short={short}
          device={device}
          read={data ?? null}
          error={error}
          silent={silent}
          reload={reloadAll}
          unsaved={tellMode}
        />
      </div>
      {leaveBar}
    </>
  )
}
