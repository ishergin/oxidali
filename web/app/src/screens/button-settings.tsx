import { useEffect } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonRecord, ButtonSettings, InputButton, InputDeviceDetail } from '../api/types'
import { Card, TriSwitch } from '../components/ui'
import { ADAPTER, ago } from '../format'
import { useLive } from '../hooks'
import { runOp } from '../toast'
import { BUTTON_TYPES, PORT_MODE_CHOICES, hasKnob, serialText } from './button-view'
import { ApplicationControllerRow, Row } from './input-rows'

const STATUS_APPLICATION_ACTIVE = 1 << 3

function Picks<T extends string>({
  label,
  choices,
  value,
}: {
  label: string
  choices: readonly (readonly [T, string])[]
  value: T | null
}) {
  return (
    <span class="picks" role="group" aria-label={label}>
      {choices.map(([choice, text]) => (
        <button key={choice} class={`selchip${choice === value ? ' on' : ''}`} aria-pressed={choice === value} disabled>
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

function RecordRows({ record }: { record: ButtonRecord }) {
  return (
    <>
      <Row controls k="Connected">
        <Picks label="Connected" choices={PORT_MODE_CHOICES} value={record.port_mode} />
      </Row>
      {hasKnob(record.port_mode) && (
        <Row controls k="Turning right">
          <Picks label="Turning right" choices={DIRECTIONS} value={record.encoder_reversed ? 'less' : 'more'} />
        </Row>
      )}
      <Row controls k="Indicator LEDs" hint="On when the board has them.">
        <TriSwitch on={record.indicators_fitted} set={() => undefined} disabled />
      </Row>
    </>
  )
}

function ButtonCard({ held, read }: { held: ButtonSettings | null; read: () => void }) {
  return (
    <Card title="Button">
      {held?.settings ? (
        <RecordRows record={held.settings} />
      ) : (
        <div class="empty">{held ? 'The settings of this button have not been read yet.' : 'Loading…'}</div>
      )}
      <div class="foot">
        <span>{held?.read_at_ms ? `Read from the button ${ago(held.read_at_ms)}` : 'Never read'}</span>
        <span class="spacer" />
        <button class="btn sm" title="Read the settings from the button again" onClick={read}>
          Read again
        </button>
      </div>
    </Card>
  )
}

function DeviceCard({ device, button }: { device: InputDeviceDetail; button: InputButton | undefined }) {
  const identity = button?.identity
  return (
    <Card title="Device">
      <Row controls k="Firmware">{identity?.firmware ?? '—'}</Row>
      <Row controls k="Board">{identity?.hardware ?? '—'}</Row>
      <Row controls k="Serial number">
        {identity ? serialText(identity.serial) : '—'}
      </Row>
      <Row controls k="Last answer">{device.last_seen_ms !== null ? ago(device.last_seen_ms) : 'not seen'}</Row>
    </Card>
  )
}

function WithoutControllerCard({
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
  const status = device.device_status
  const group = button?.presence.controllers_group ?? null
  return (
    <Card title="Without the controller">
      <ApplicationControllerRow
        label="The button acts itself"
        hint="Off: the button only ever sends events."
        short={short}
        active={status === null ? null : (status & STATUS_APPLICATION_ACTIVE) !== 0}
        redundancyPeer={device.redundancy_peer}
        reload={reload}
      />
      <Row
        controls
        k="How it knows"
        hint="After the event the button asks whether a controller is running. An answer: it does nothing more. Silence, twice: it does the action itself."
      >
        It asks at the press
      </Row>
      <Row
        controls
        k="Whom it asks"
        hint="The controllers, both of a pair. Never the lamps while a controller answers."
      >
        {group === null ? <span class="faint">no group yet</span> : `Device group ${group}`}
      </Row>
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
  const read = () =>
    void runOp('button settings', () => api.refreshButtonSettings(ADAPTER, short)).then(reloadSettings)
  return (
    <div class="cols">
      <div class="stack">
        <ButtonCard held={data ?? null} read={read} />
        <DeviceCard device={device} button={button} />
      </div>
      <WithoutControllerCard short={short} device={device} button={button} reload={reload} />
    </div>
  )
}
