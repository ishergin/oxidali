import type { ComponentChildren } from 'preact'
import { useState } from 'preact/hooks'

import { api, ApiError, awaitOperation } from '../api/client'
import type { ButtonCandidate, ButtonFirmware, ButtonPackage, ButtonUpdate } from '../api/types'
import { Badge, Chip } from '../components/ui'
import { ADAPTER, bytes, pad2 } from '../format'
import { useLive } from '../hooks'
import { notify } from '../toast'
import {
  buttonsText,
  firmwareRows,
  type FirmwareRow,
  isRunning,
  type KnownButton,
  outcomeHint,
  outcomeTitle,
  refusalText,
  retryable,
  shownUpdate,
  timeLeft,
} from './button-firmware-view'
import { crc32, packageBytes, partsOf } from './button-package'

const TITLE = 'Button firmware'
const NO_FIRMWARE: ButtonFirmware = { package: null, update: null }
const NO_CANDIDATES: ButtonCandidate[] = []

const refused = (error: unknown) =>
  notify(TITLE, 'failed', refusalText(error instanceof ApiError ? error : { message: String((error as Error).message) }))

async function sendPackage(file: File) {
  const content = packageBytes(await file.text())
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

function Rows({ rows, picked, toggle }: { rows: FirmwareRow[]; picked?: ReadonlySet<number>; toggle?: (short: number) => void }) {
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
            <tr key={row.short}>
              {toggle && (
                <td>
                  <label class="ck">
                    <input
                      type="checkbox"
                      id={`bfw${row.short}`}
                      aria-label={row.name}
                      disabled={!row.selectable}
                      checked={picked?.has(row.short) ?? false}
                      onChange={() => toggle(row.short)}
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
  start: (shorts: number[]) => void
  upload: (file: File) => void
}

function Choice({ held, rows, act }: { held: ButtonPackage | null; rows: FirmwareRow[]; act: Actions }) {
  const [left, setLeft] = useState<ReadonlySet<number>>(new Set())
  const picked = new Set(rows.filter((row) => row.selectable && !left.has(row.short)).map((row) => row.short))
  const toggle = (short: number) => {
    const next = new Set(left)
    if (!next.delete(short)) next.add(short)
    setLeft(next)
  }
  const title = held ? `DB4B ${held.version}` : 'No file yet'
  const hint = held ? `${bytes(held.image_bytes)}, ${boardText(held)}` : 'Choose the update file made with the firmware.'
  return (
    <>
      <Head title={title} hint={hint}>
        <FilePick label={held ? 'Other file…' : 'Choose file…'} busy={act.busy} pick={act.upload} />
        {held && (
          <button class="btn primary" disabled={act.busy || picked.size === 0} onClick={() => act.start([...picked])}>
            Update {buttonsText(picked.size)}
          </button>
        )}
      </Head>
      <Rows rows={rows} picked={picked} toggle={toggle} />
    </>
  )
}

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
      <Head title={`Sending ${update.version}`} hint={`${timeLeft(update.seconds_left)} The buttons and the light work as usual.`}>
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

function Outcome({ update, rows, act, leave }: { update: ButtonUpdate; rows: FirmwareRow[]; act: Actions; leave: () => void }) {
  const nameOf = (short: number) => rows.find((row) => row.short === short)?.name ?? `SA ${pad2(short)}`
  const again = retryable(update)
  return (
    <>
      <Head title={outcomeTitle(update)} hint={outcomeHint(update, nameOf)}>
        <button class="btn ghost" onClick={leave}>All buttons</button>
        {again.length > 0 && (
          <button class="btn" disabled={act.busy} onClick={() => act.start(again)}>
            Try {again.length === 1 ? nameOf(again[0]) : buttonsText(again.length)} again
          </button>
        )}
      </Head>
      <Rows rows={rows} />
    </>
  )
}

function useKnownButtons(): KnownButton[] {
  const list = useLive(() => api.inputDevices(ADAPTER), ['input'])
  const rows = list.data?.input_devices ?? []
  return rows.map(({ short_address: short, name, link }) => ({ short, name, link }))
}

function useButtonFirmware() {
  const state = useLive(() => api.buttonFirmware(), ['operations'], {
    onEvent: (event) => {
      if (event.type === 'ButtonFirmware') state.publish(event.payload as ButtonFirmware)
      return true
    },
  })
  const firmware = state.data ?? NO_FIRMWARE
  const moment = `${firmware.package?.version ?? ''}/${firmware.update?.phase ?? ''}`
  const candidates = useLive(() => api.buttonFirmwareButtons(), ['input'], { deps: [moment] })
  return { firmware, loaded: state.data !== null, error: state.error, reload: state.reload, candidates: candidates.data ?? NO_CANDIDATES }
}

export function ButtonFirmwareScreen() {
  const known = useKnownButtons()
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
    start: (shorts) => void during(() => api.startButtonUpdate(ADAPTER, shorts)),
    upload: (file) => void during(() => sendPackage(file)),
  }
  const update = shownUpdate(firmware, left)
  const own = candidates.filter((one) => one.adapter_id === ADAPTER)
  const rows = firmwareRows(own, known, firmware.package?.version ?? null, update)
  if (!loaded) return <div class="empty" role="status">{error ? `Could not read it: ${error}` : 'Loading…'}</div>
  return (
    <div class="button-firmware">
      <div class="head">
        <h1>{TITLE}</h1>
        <span class="sub">System</span>
      </div>
      <div class="card">
        {update === null ? (
          <Choice held={firmware.package} rows={rows} act={act} />
        ) : isRunning(update) ? (
          <Running update={update} rows={rows} busy={busy} cancel={() => void during(() => api.cancelOperation(update.operation_id))} />
        ) : (
          <Outcome update={update} rows={rows} act={act} leave={() => setLeft(update.operation_id)} />
        )}
        {rows.length === 0 && <div class="empty">No DB4B button is known. Scan the input devices first.</div>}
      </div>
    </div>
  )
}
