import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputButton, InputDeviceSummary } from '../api/types'
import type { WsEvent } from '../api/ws'
import { Loaded } from '../components/loaded'
import { Badge, Chip } from '../components/ui'
import { ADAPTER, ago, pad2, registerDeviceNow } from '../format'
import { useLive } from '../hooks'
import type { InputFeedPayload } from '../rule-feed'
import { nav } from '../router'
import { runOp } from '../toast'
import { buttonNote } from './button-view'
import { silentInputs } from './input-link'
import { heardText } from './key-view'
import { InputState } from './input-state'
import { useButtons } from './use-buttons'

function instanceTypeLabel(d: InputDeviceSummary) {
  const t = d.first_instance_type
  if (t === null || t === undefined) return <span class="faint it">not read</span>
  const name =
    t === 1
      ? '301 button'
      : t === 2
        ? '302 absolute'
        : t === 3
          ? '303 occupancy'
          : t === 4
            ? '304 light'
            : `type ${t}`
  return <Badge>{name}</Badge>
}

function deviceType(d: InputDeviceSummary, button: InputButton | undefined) {
  if (d.product !== 'db4b') return instanceTypeLabel(d)
  const note = button && buttonNote(button)
  return (
    <>
      <Badge>DB4B</Badge>
      {note && <span class="note">{note}</span>}
    </>
  )
}

const HEARD_MS = 5000

interface Heard {
  short: number
  instance: number
  event: string
}

function useHeard(): [Heard | null, (event: WsEvent) => void] {
  const [heard, hear] = useState<Heard | null>(null)
  useEffect(() => {
    if (heard === null) return
    const fades = setTimeout(() => hear(null), HEARD_MS)
    return () => clearTimeout(fades)
  }, [heard])
  const listen = (event: WsEvent) => {
    const { short_address: short, instance_number: instance, event: name } = (event.payload ?? {}) as InputFeedPayload
    if (event.type !== 'DaliInputEventObservedEvent' || short == null || instance == null || !name) return
    hear({ short, instance, event: name })
  }
  return [heard, listen]
}

function lastEvent(d: InputDeviceSummary, button: InputButton | undefined, heard: Heard | null) {
  if (heard) return `${heardText(heard, d.product === 'db4b' ? (button?.port_mode ?? null) : undefined)}, now`
  return d.last_event_at_ms !== null ? ago(d.last_event_at_ms) : '—'
}

export function InputDevicesScreen() {
  const [heard, listen] = useHeard()
  const list = useLive(async () => {
    const devices = await api.inputDevices(ADAPTER)
    registerDeviceNow(devices.now_ms)
    return devices
  }, ['input'], { onEvent: listen })
  const rows = list.data?.input_devices ?? []
  const { buttons, reload: reloadButtons } = useButtons(rows)
  const afterScan = () => Promise.all([list.reload(), reloadButtons()])

  return (
    <div class="input-devices">
      <div class="crumbs">
        <a href="#/">Adapter {ADAPTER}</a> / Input devices
      </div>
      <div class="head">
        <h1>Input devices</h1>
        <span class="sub">
          {list.data ? `${rows.length} known` : '…'}
          {silentInputs(rows)}
        </span>
        <span class="spacer" />
        <button
          class="btn"
          onClick={() =>
            void runOp('input scan', () => api.scanInputDevices(ADAPTER)).then(afterScan)
          }
        >
          ⌕ Scan
        </button>
        <button
          class="btn warned"
          title="Opens a 15-minute INITIALISE session and silences event traffic while it runs"
          onClick={() =>
            void runOp('input commissioning', () => api.commissionInputDevices(ADAPTER)).then(afterScan)
          }
        >
          Commission
        </button>
      </div>
      <p class="hint">
        <b>Separate address space.</b> A control device at short address 3 and a luminaire at
        short address 3 are different units — this list never collides with Physical devices.
        Events drive local rules and, when exposed, Home Assistant.
      </p>

      <Loaded what="the input devices" data={list.data} error={list.error}>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>SA</th>
                <th>Name</th>
                <th>Type</th>
                <th>State</th>
                <th>Instances</th>
                <th>HA</th>
                <th>Last event</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((d) => (
                <tr
                  key={d.short_address}
                  class={heard?.short === d.short_address ? 'click now' : 'click'}
                  onClick={() => nav(`/input-devices/${d.short_address}`)}
                >
                  <td>
                    <Badge cls="addr">SA {pad2(d.short_address)}</Badge>
                  </td>
                  <td>
                    {d.name ? (
                      <span class="nm">{d.name}</span>
                    ) : (
                      <span class="nm faint">— unnamed</span>
                    )}
                  </td>
                  <td>{deviceType(d, buttons.get(d.short_address))}</td>
                  <td>
                    <InputState device={d} button={buttons.get(d.short_address)} />
                    {buttons.get(d.short_address)?.changed_elsewhere && (
                      <span class="note" title="A phone or another tool changed the settings of this button after they were last saved here">
                        changed on the button
                      </span>
                    )}
                  </td>
                  <td>{d.instance_count}</td>
                  <td>
                    {d.ha_expose ? <Chip cls="ok">exposed</Chip> : <Chip cls="idle">hidden</Chip>}
                  </td>
                  <td class="faint">
                    {lastEvent(d, buttons.get(d.short_address), heard?.short === d.short_address ? heard : null)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {list.data && rows.length === 0 && (
            <div class="empty">Nothing scanned yet — run "Scan".</div>
          )}
        </div>
      </Loaded>
    </div>
  )
}
