import type { ComponentChildren } from 'preact'

import { api } from '../api/client'
import type { InputDeviceDetail, InputInstance } from '../api/types'
import { Notice } from '../components/notice'
import { BitChips, Card } from '../components/ui'
import { ADAPTER } from '../format'
import { runOp } from '../toast'

type Bits = readonly (readonly [number, string, string])[]

const named = (names: string[]): Bits => names.map((name, bit) => [1 << bit, name, 'warn'] as const)

const DEVICE_BITS = named([
  'short address',
  'device groups',
  'operating mode',
  'application active',
  'power cycle notification',
])

const INSTANCE_103_BITS = named([
  'instance group 0',
  'instance group 1',
  'instance group 2',
  'instance active',
  'event priority',
  'event filter',
  'event scheme',
])

const INSTANCE_3XX_BITS: Record<number, Bits> = {
  1: named(['short timer', 'double timer', 'repeat timer', 'stuck timer']),
  2: named(['report timer', 'deadtime timer']),
  3: named(['report timer', 'hold timer', 'deadtime timer']),
  4: named(['report timer', 'deadtime timer', 'hysteresis', 'hysteresis min']),
}

const FEATURE_BITS = named([
  'feedback timing',
  'active brightness',
  'active colour',
  'inactive brightness',
  'inactive colour',
  'active volume',
  'active pitch',
])

const UNNAMED_BITS = named(['bit 0', 'bit 1', 'bit 2', 'bit 3', 'bit 4', 'bit 5', 'bit 6', 'bit 7'])

const DEVICE_SHORT_ADDRESS = 1 << 0

const HELD_TITLE =
  'IEC 62386-333 — a variable listed here is set on the device itself. The device discards a bus write to it, silently, until it is handed back.'

function Held({ k, value, bits }: { k: string; value: number | null; bits: Bits }) {
  if (value === null) return null
  return (
    <div class="attr controls">
      <span class="k" title={HELD_TITLE}>
        {k}
      </span>
      <span class="v">
        <span class="chips">
          <BitChips value={value} bits={bits} />
        </span>
      </span>
      <span />
    </div>
  )
}

function HandBack({ label, title, send }: { label: string; title: string; send: () => Promise<unknown> }) {
  return (
    <button class="btn sm" title={title} onClick={() => void send()}>
      {label}
    </button>
  )
}

const nonZero = (value: number | null) => value !== null && value !== 0

export function InstanceManualConfig({
  short,
  inst,
  reload,
}: {
  short: number
  inst: InputInstance
  reload: () => void
}) {
  const held = inst.manual_config
  if (held.instance_103 === null && held.instance_3xx === null && held.feature === null) return null
  const body: Record<string, number> = {}
  if (nonZero(held.instance_103)) body.instance_103 = 0
  if (nonZero(held.instance_3xx)) body.instance_3xx = 0
  if (nonZero(held.feature)) body.feature = 0
  const send = () =>
    runOp('hand back to bus', () =>
      api.setInputInstanceManualConfig(ADAPTER, short, inst.instance_number, body),
    ).then(reload)
  const action: ComponentChildren = Object.keys(body).length > 0 && (
    <HandBack
      label="Hand back to bus"
      title="SET MANUAL CONFIGURATION with 0 for every part that holds a variable: proved DTR0, a send-twice pair, read back."
      send={send}
    />
  )
  return (
    <Card title="Local control · Part 333" action={action} span2>
      <Held k="Part 103 variables" value={held.instance_103} bits={INSTANCE_103_BITS} />
      <Held
        k="Type variables"
        value={held.instance_3xx}
        bits={INSTANCE_3XX_BITS[inst.instance_type ?? -1] ?? UNNAMED_BITS}
      />
      <Held k="Indicator variables" value={held.feature} bits={FEATURE_BITS} />
      {inst.manual_config_active && (
        <Notice tone="warning">
          Variables under local control: the device discards bus writes to them, silently.
        </Notice>
      )}
    </Card>
  )
}

export function DeviceManualConfig({
  short,
  d,
  reload,
}: {
  short: number
  d: InputDeviceDetail
  reload: () => void
}) {
  const held = d.manual_config
  if (held.device === null && held.feature === null) return null
  const body: Record<string, number> = {}
  const kept = (held.device ?? 0) & DEVICE_SHORT_ADDRESS
  if (held.device !== null && held.device !== kept) body.device = kept
  if (nonZero(held.feature)) body.feature = 0
  const offered = Object.keys(body).length > 0 && !d.redundancy_peer
  const send = () =>
    runOp('hand back to bus', () => api.setInputDeviceManualConfig(ADAPTER, short, body)).then(reload)
  return (
    <>
      <Held k="Local control" value={held.device} bits={DEVICE_BITS} />
      <Held k="Local indicator" value={held.feature} bits={FEATURE_BITS} />
      {offered && (
        <div class="attr controls">
          <span class="k" />
          <span class="v">
            <HandBack
              label="Hand back to bus"
              title="Hands every device-level variable back except the short address: a device that releases its short address un-addresses itself (333 §9.4.5.2), so that bit is left as it is."
              send={send}
            />
          </span>
          <span />
        </div>
      )}
    </>
  )
}
