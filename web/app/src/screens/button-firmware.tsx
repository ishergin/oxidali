import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'

import { api, ApiError, awaitOperation } from '../api/client'
import type { ButtonFirmware, ButtonPackage, ButtonUpdate, ChosenButton } from '../api/types'
import { Badge, Chip } from '../components/ui'
import { ADAPTER, bytes, pad2 } from '../format'
import { useLive } from '../hooks'
import { notify } from '../toast'
import {
  buttonsText,
  chosenButtons,
  emptyText,
  firmwareRows,
  type FirmwareRow,
  firstChoice,
  isRunning,
  type KnownButton,
  outcomeHint,
  outcomeTitle,
  refusalText,
  retryable,
  sendingText,
  shownUpdate,
} from './button-firmware-view'
import { contentOf, crc32, partsOf } from './button-package'

const TITLE = 'Button firmware'
const NO_FIRMWARE: ButtonFirmware = { package: null, update: null }

const refused = (error: unknown) =>
  notify(TITLE, 'failed', refusalText(error instanceof ApiError ? error : { message: String((error as Error).message) }))

async function sendPackage(file: File) {
  const content = await contentOf(file)
  for (const [number, part] of partsOf(content).entries()) await api.putButtonPackagePart(number, part)
  const kept = await awaitOperation(await api.storeButtonPackage(content.length, crc32(content)))
  if (kept.status !== 'succeeded') throw new Error('The controller could not keep the file. Try again.')
}

function FilePick({ label, busy, pick }: { label: string; busy: boolean; pick: (file: File) => void }) {
  return (
    <label class={`btn ghost filepick${busy ? ' off' : ''}`}>
      {busy ? 'Sending the file…' : label}
      <input
        type="file"
        disabled={busy}
        onChange={(event) => {
          const input = event.currentTarget
          const file = input.files?.[0]
          input.value = ''
          if (file) pick(file)
        }}
      />
    </label>
  )
}

function Head({ title, hint, children }: { title: string; hint: string | null; children?: ComponentChildren }) {
  return (
    <div class="bfw-head">
      <span class="k" aria-live="polite">
        {title}
        {hint && <span class="rowhint">{hint}</span>}
      </span>
      <span class="v">{children}</span>
    </div>
  )
}

interface Listed {
  rows: FirmwareRow[]
  picked?: ReadonlySet<string>
  toggle?: (serial: string) => void
  waits?: boolean
}

function Rows({ rows, picked, toggle, waits = false }: Listed) {
  const chip = ({ state }: FirmwareRow) => <Chip cls={state.cls}>{state.text}</Chip>
  return (
    <div class="wrap">
      <table>
        <thead>
          <tr>
            {toggle && <th aria-label="Chosen" />}
            <th>Name</th>
            <th>SA</th>
            <th>Version</th>
            <th class="st">State</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.serial}>
              {toggle && (
                <td>
                  <label class="ck">
                    <input
                      type="checkbox"
                      id={`bfw${row.short}`}
                      aria-label={row.name}
                      disabled={waits || !row.selectable}
                      checked={row.selectable && (picked?.has(row.serial) ?? false)}
                      onChange={() => toggle(row.serial)}
                    />
                  </label>
                </td>
              )}
              <td>
                {toggle ? <label for={`bfw${row.short}`}>{row.name}</label> : row.name}
                <span class="narrow">{chip(row)}</span>
              </td>
              <td><Badge cls="addr">SA {pad2(row.short)}</Badge></td>
              <td class="mono">{row.version}</td>
              <td class="st">{chip(row)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function boardText({ hardware_from, hardware_to }: ButtonPackage): string {
  return hardware_from === hardware_to ? `for board ${hardware_from}` : `for boards ${hardware_from} to ${hardware_to}`
}

interface Actions {
  busy: boolean
  start: (buttons: ChosenButton[]) => void
  upload: (file: File) => void
}

const NOTHING: ReadonlySet<string> = new Set()

interface Choosing {
  held: ButtonPackage | null
  rows: FirmwareRow[]
  readFor: string | null
  act: Actions
}

function Choice({ held, rows, readFor, act }: Choosing) {
  const [picked, setPicked] = useState<{ file: string | null; serials: ReadonlySet<string> }>({ file: null, serials: NOTHING })
  const file = held?.id ?? null
  useEffect(() => {
    if (file !== null && readFor === file && picked.file !== file) setPicked({ file, serials: firstChoice(rows) })
  }, [file, readFor, picked.file, rows])
  const waits = picked.file !== file
  const serials = waits ? NOTHING : picked.serials
  const chosen = chosenButtons(rows, serials)
  const toggle = (serial: string) => {
    const next = new Set(serials)
    if (!next.delete(serial)) next.add(serial)
    setPicked({ file, serials: next })
  }
  const title = held ? `DB4B ${held.version}` : 'No file yet'
  const hint = held ? `${bytes(held.image_bytes)}, ${boardText(held)}` : 'Choose the update file made with the firmware.'
  return (
    <>
      <Head title={title} hint={hint}>
        <FilePick label={held ? 'Other file…' : 'Choose file…'} busy={act.busy} pick={act.upload} />
        {held && (
          <button class="btn primary" disabled={act.busy || chosen.length === 0} onClick={() => act.start(chosen)}>
            Update {buttonsText(chosen.length)}
          </button>
        )}
      </Head>
      <Rows rows={rows} picked={serials} toggle={toggle} waits={waits} />
    </>
  )
}

const nameIn = (rows: FirmwareRow[]) => (short: number) =>
  rows.find((row) => row.short === short)?.name ?? `SA ${pad2(short)}`

function Running({ update, rows, busy, cancel }: { update: ButtonUpdate; rows: FirmwareRow[]; busy: boolean; cancel: () => void }) {
  if (update.phase === 'trying') {
    const hint = 'A button that has trouble with it goes back to its old version by itself within 30 min.'
    return (
      <>
        <Head title={`${update.version} is being tried`} hint={hint} />
        <Rows rows={rows} />
      </>
    )
  }
  return (
    <>
      <Head {...sendingText(update, nameIn(rows))}>
        {update.percent} %
        <button class="btn ghost" disabled={busy} onClick={cancel}>Cancel</button>
      </Head>
      <div class="prog" role="progressbar" aria-label="Sent" aria-valuemin={0} aria-valuemax={100} aria-valuenow={update.percent}>
        <i style={{ width: `${update.percent}%` }} />
      </div>
      <Rows rows={rows} />
    </>
  )
}

interface Ended {
  update: ButtonUpdate
  rows: FirmwareRow[]
  offered: string | null
  again: ChosenButton[]
  act: Actions
  leave: () => void
}

function Outcome({ update, rows, offered, again, act, leave }: Ended) {
  const nameOf = nameIn(rows)
  return (
    <>
      <Head title={outcomeTitle(update)} hint={outcomeHint(update, nameOf, offered)}>
        <button class="btn ghost" onClick={leave}>All buttons</button>
        {again.length > 0 && (
          <button class="btn" disabled={act.busy} onClick={() => act.start(again)}>
            Try {again.length === 1 ? nameOf(again[0].short_address) : buttonsText(again.length)} again
          </button>
        )}
      </Head>
      <Rows rows={rows} />
    </>
  )
}

function useKnownButtons(): { known: KnownButton[]; asked: boolean } {
  const list = useLive(() => api.inputDevices(ADAPTER), ['input'])
  const rows = list.data?.input_devices ?? []
  const known = rows.map(({ short_address: short, name, link }) => ({ short, name, link }))
  return { known, asked: list.data !== null || list.error !== null }
}

function useButtonFirmware() {
  const state = useLive(() => api.buttonFirmware(), ['operations'], {
    onEvent: (event) => {
      if (event.type === 'ButtonFirmware') state.publish(event.payload as ButtonFirmware)
      return true
    },
  })
  const firmware = state.data ?? NO_FIRMWARE
  const file = firmware.package?.id ?? null
  const moment = `${file ?? ''}/${firmware.update?.phase ?? ''}`
  const candidates = useLive(() => api.buttonFirmwareButtons().then((buttons) => ({ file, buttons })), ['input'])
  const readAt = useRef(moment)
  useEffect(() => {
    if (readAt.current === moment) return
    readAt.current = moment
    void candidates.reload()
  }, [moment, candidates.reload])
  const reload = () => Promise.all([state.reload(), candidates.reload()])
  return { firmware, loaded: state.data !== null, error: state.error, reload, candidates }
}

export function ButtonFirmwareSection() {
  const { known, asked } = useKnownButtons()
  const { firmware, loaded, error, reload, candidates } = useButtonFirmware()
  const [busy, setBusy] = useState(false)
  const [left, setLeft] = useState<string | null>(null)
  const during = async (deed: () => Promise<unknown>) => {
    setBusy(true)
    try {
      await deed()
    } catch (cause) {
      refused(cause)
    } finally {
      await reload()
      setBusy(false)
    }
  }
  const act: Actions = {
    busy,
    start: (buttons) => void during(() => api.startButtonUpdate(ADAPTER, firmware.package?.id ?? '', buttons)),
    upload: (file) => void during(() => sendPackage(file)),
  }
  const update = shownUpdate(firmware, left)
  const own = candidates.data?.buttons.filter((one) => one.adapter_id === ADAPTER) ?? null
  const offered = firmware.package?.version ?? null
  const rows = firmwareRows(own ?? [], known, offered, update)
  const empty = emptyText(own, candidates.error)
  return (
    <section class="button-firmware" aria-labelledby="firmware-buttons">
      <h2 id="firmware-buttons">DB4B buttons</h2>
      <div class="card">
        {!loaded ? (
          <div class="empty" role="status">{error ? `Could not read the button firmware: ${error}` : 'Loading…'}</div>
        ) : update === null ? (
          <Choice held={firmware.package} rows={rows} readFor={asked ? (candidates.data?.file ?? null) : null} act={act} />
        ) : isRunning(update) ? (
          <Running update={update} rows={rows} busy={busy} cancel={() => void during(() => api.cancelOperation(update.operation_id))} />
        ) : (
          <Outcome
            update={update}
            rows={rows}
            offered={offered}
            again={retryable(update, own ?? [], offered)}
            act={act}
            leave={() => setLeft(update.operation_id)}
          />
        )}
        {loaded && empty && <div class="empty" role="status">{empty}</div>}
      </div>
    </section>
  )
}
