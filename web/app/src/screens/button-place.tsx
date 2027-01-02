import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputButton, InputDeviceDetail, OperationAccepted } from '../api/types'
import { Notice } from '../components/notice'
import { Card } from '../components/ui'
import { ADAPTER, ago } from '../format'
import { useLive } from '../hooks'
import { opCommitted, runOp } from '../toast'
import { type PlaceChange, newcomerCost, newcomerText, replaceBlock, resetBlock } from './button-place-view'
import { serialText } from './button-view'
import { Row } from './input-rows'
import { otherButtons } from './key-layouts'

function AskFoot({
  busy,
  doing,
  verb,
  blocked,
  cancel,
  act,
}: {
  busy: boolean
  doing: string
  verb: string
  blocked: boolean
  cancel: () => void
  act: () => void
}) {
  return (
    <div class="foot">
      <span>{busy ? doing : ''}</span>
      <span class="footacts">
        <button class="btn ghost" disabled={busy} onClick={cancel}>
          Cancel
        </button>
        <button class="btn primary" disabled={busy || blocked} onClick={act}>
          {verb}
        </button>
      </span>
    </div>
  )
}

type Ask = {
  short: number
  busy: boolean
  cancel: () => void
  run: (title: string, job: () => Promise<OperationAccepted>) => void
}

function AskReplace({ short, busy, cancel, run }: Ask) {
  const { data } = useLive(() => api.inputDevices(ADAPTER), ['input'])
  const [picked, pick] = useState<number | null>(null)
  const rows = otherButtons(data?.input_devices ?? [], short)
  const chosen = rows.find((row) => row.short_address === picked)
  return (
    <>
      {rows.length > 0 && (
        <Row controls k="New button" hint="Identify on its own page tells which one it is.">
          <span class="picks" role="group" aria-label="New button">
            {rows.map((row) => (
              <button
                key={row.short_address}
                class={`selchip${row === chosen ? ' on' : ''}`}
                aria-pressed={row === chosen}
                disabled={busy}
                onClick={() => pick(row.short_address)}
              >
                {newcomerText(row)}
              </button>
            ))}
          </span>
        </Row>
      )}
      {data && rows.length === 0 && (
        <Notice tone="note">
          No other DB4B button is known. Wire the new one, give it an address with Commission in{' '}
          <a href="#/input-devices">Input devices</a>, scan, and come back.
        </Notice>
      )}
      {chosen && <Notice tone="note">{newcomerCost(chosen)}</Notice>}
      <AskFoot
        busy={busy}
        doing="Setting up the new button…"
        verb="Replace"
        blocked={!chosen}
        cancel={cancel}
        act={() => chosen && run('replace button', () => api.replaceButton(ADAPTER, short, chosen.short_address))}
      />
    </>
  )
}

function AskReset({ short, busy, cancel, run }: Ask) {
  return (
    <>
      <Notice tone="note">
        Every key stops doing anything, with the controller and without it. No rule starts from this button until you
        set up its events again.
      </Notice>
      <AskFoot
        busy={busy}
        doing="Resetting the button…"
        verb="Reset"
        blocked={false}
        cancel={cancel}
        act={() => run('factory settings', () => api.resetButton(ADAPTER, short))}
      />
    </>
  )
}

function ChangeRow({ k, hint, verb, block, open }: { k: string; hint: string; verb: string; block: string | null; open: () => void }) {
  return (
    <Row controls k={k} hint={hint}>
      <button class="btn sm" disabled={block !== null} title={block ?? undefined} onClick={open}>
        {verb}
      </button>
    </Row>
  )
}

export function DeviceCard({
  short,
  device,
  button,
  settingsRead,
  asked,
  ask,
  reload,
}: {
  short: number
  device: InputDeviceDetail
  button: InputButton | undefined
  settingsRead: boolean
  asked: PlaceChange | null
  ask: (change: PlaceChange | null) => void
  reload: () => Promise<unknown>
}) {
  const [busy, setBusy] = useState(false)
  const identity = button?.identity
  const run = async (title: string, job: () => Promise<OperationAccepted>) => {
    setBusy(true)
    const done = opCommitted(await runOp(title, job))
    await reload()
    setBusy(false)
    if (done) ask(null)
  }
  const asking: Ask = { short, busy, cancel: () => ask(null), run: (title, job) => void run(title, job) }
  return (
    <Card title="Device">
      <Row controls k="Firmware">{identity?.firmware ?? '—'}</Row>
      <Row controls k="Board">{identity?.hardware ?? '—'}</Row>
      <Row controls k="Serial number">
        {identity ? serialText(identity.serial) : '—'}
      </Row>
      <Row controls k="Last answer">{device.last_seen_ms !== null ? ago(device.last_seen_ms) : 'not seen'}</Row>
      <ChangeRow
        k="Replace"
        hint="A new button takes this address, name, keys and rules."
        verb="Replace…"
        block={busy ? '' : replaceBlock(button, settingsRead)}
        open={() => ask('replace')}
      />
      {asked === 'replace' && <AskReplace {...asking} />}
      <ChangeRow
        k="Factory settings"
        hint="Clears the keys; the address and the name stay."
        verb="Reset…"
        block={busy ? '' : resetBlock(button)}
        open={() => ask('reset')}
      />
      {asked === 'reset' && <AskReset {...asking} />}
    </Card>
  )
}
