import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputButton, InputDeviceDetail, InputInstance, ReadValue } from '../api/types'
import {
  Badge,
  BitChips,
  Card,
  Chip,
  EditableName,
  EditableText,
  Switch,
  TriSwitch,
  useConfirmTap,
} from '../components/ui'
import { ADAPTER, ago, daliVersion, deviceNow, hex2, pad2, registerDeviceNow } from '../format'
import { useLive } from '../hooks'
import { nav } from '../router'
import { mutate, notify, runOp } from '../toast'
import { serialText } from './button-view'
import { DeviceManualConfig, InstanceManualConfig } from './input-manual-config'
import { InputState } from './input-state'
import { useButtons } from './use-buttons'
import {
  CHANNELS,
  CHANNEL_LEVELS,
  type ColourChannel,
  type Picks,
  TIMING_FIELDS,
  allPicked,
  channelLabel,
  colourChannel,
  colourCss,
  decodeTiming,
  encodeTiming,
  timingOptions,
  timingText,
  withColourChannel,
  withPicks,
  withoutPick,
} from './feedback-view'
import { carriesInputValue, eventCode } from './input-event-view'
import { HaDeviceChoice, useClusterDevice } from './ha-device'
import { haDeviceReason, haDeviceShown } from './ha-device-view'

const DEV_CAPS: (readonly [number, string])[] = [
  [1 << 0, 'application controller'],
  [1 << 1, 'has instances'],
]

const DEV_STATUS: (readonly [number, string, string])[] = [
  [1 << 0, 'device error', 'err'],
  [1 << 1, 'quiescent', 'warn'],
  [1 << 2, 'address is MASK', 'warn'],
  [1 << 3, 'application active', 'ok'],
  [1 << 4, 'controller error', 'err'],
  [1 << 5, 'power cycle seen', 'warn'],
  [1 << 6, 'reset state', 'warn'],
]

const CAP_APPLICATION_CONTROLLER = 1 << 0
const hasApplicationController = (d: Pick<InputDeviceDetail, 'product' | 'device_capabilities'>) =>
  d.product === 'db4b' || ((d.device_capabilities ?? 0) & CAP_APPLICATION_CONTROLLER) !== 0
const STATUS_APPLICATION_ACTIVE = 1 << 3

const APPLICATION_CONTROLLER_TITLE =
  "103 §9.9.1 — this unit drives gear by itself. Switched off (DISABLE APPLICATION CONTROLLER) it sends no forward frames, still answers queries, and its instances keep sending events. Kept in the device's NVM; proved by status bit 3. While it is on it answers the redundancy probe, so a standby controller sees the bus as owned."

function ApplicationControllerRow({
  short,
  active,
  redundancyPeer,
  reload,
}: {
  short: number
  active: boolean | null
  redundancyPeer: boolean
  reload: () => void
}) {
  if (redundancyPeer) {
    return (
      <Row
        k="Application controller"
        title="This unit is the redundancy peer. Its application controller is switched by the role handover in Redundancy, never from here."
      >
        <span class="faint">switched by redundancy handover</span>
      </Row>
    )
  }
  const set = (enabled: boolean) =>
    void runOp('application controller', () =>
      api.setInputApplicationController(ADAPTER, short, enabled),
    ).then(reload)
  return (
    <Row
      k="Application controller"
      title={APPLICATION_CONTROLLER_TITLE}
      prov={active === null ? null : undefined}
    >
      <TriSwitch on={active} set={set} />
    </Row>
  )
}

const INSTANCE_ACTIVE = 1 << 1
const INSTANCE_ERROR = 1 << 0

const FB_CAP_BRIGHTNESS = 1 << 1
const FB_CAP_COLOUR = 1 << 2
const FB_CAPS: (readonly [number, string])[] = [
  [1 << 0, 'visible'],
  [FB_CAP_BRIGHTNESS, 'brightness'],
  [FB_CAP_COLOUR, 'colour'],
  [1 << 3, 'audible'],
  [1 << 4, 'volume'],
  [1 << 5, 'pitch'],
  [1 << 6, 'common brightness'],
]

const FB_COLOUR_CAPS: (readonly [number, string])[] = [
  [1 << 0, 'red'],
  [1 << 1, 'green'],
  [1 << 2, 'blue'],
  [1 << 3, '2-bit resolution'],
  [1 << 4, 'mixing'],
  [1 << 5, 'common colour'],
]

const FILTER_BITS: { bit: number; label: string }[] = [
  { bit: 0, label: 'release' },
  { bit: 1, label: 'press' },
  { bit: 2, label: 'short_press' },
  { bit: 3, label: 'double_press' },
  { bit: 4, label: 'long_press_start' },
  { bit: 5, label: 'long_press_repeat' },
  { bit: 6, label: 'long_press_stop' },
  { bit: 7, label: 'stuck_free' },
]

function Prov({ v }: { v: ReadValue<unknown> | undefined }) {
  if (v?.read_at_ms != null) {
    return (
      <span class="src readback">
        <span class="dot" />
        read · {ago(v.read_at_ms)}
      </span>
    )
  }
  if (v?.value != null) {
    return (
      <span class="src stored">
        <span class="dot" />
        stored
      </span>
    )
  }
  return (
    <span class="src stale">
      <span class="dot" />
      never read
    </span>
  )
}

function Row({
  k,
  title,
  hint,
  controls,
  below,
  children,
  prov,
}: {
  k: string
  title?: string
  hint?: string
  controls?: boolean
  below?: boolean
  children: preact.ComponentChildren
  prov?: ReadValue<unknown> | null
}) {
  const sourced = prov !== undefined
  const shape = below ? ' below' : controls ? ' controls' : ''
  return (
    <div class={`attr${shape}${controls && sourced ? ' srccol' : ''}`}>
      <span class="k" title={title}>
        {k}
        {hint && <span class="rowhint">{hint}</span>}
      </span>
      <span class="v">{children}</span>
      {sourced ? <Prov v={prov ?? undefined} /> : <span />}
    </div>
  )
}

const CHANNEL_NAMES: Record<ColourChannel, string> = { r: 'red', g: 'green', b: 'blue' }
function byteHint(ed1: boolean, byte: number | null, unread: string): string | undefined {
  if (ed1) return undefined
  return byte === null ? unread : undefined
}

function colourHint(ed1: boolean, active: number | null, inactive: number | null): string | undefined {
  if (ed1) return undefined
  if (active === null || inactive === null) {
    return 'a colour is one byte: all three before it is sent'
  }
  return 'nothing lit is not a colour: refused (422)'
}

function ByteSelects<F extends string>({
  byte,
  fields,
  read,
  write,
  options,
  label,
  lead,
  disabled,
  onCommit,
}: {
  byte: number | null
  fields: readonly F[]
  read: (byte: number, field: F) => number
  write: (byte: number, field: F, value: number) => number
  options: (field: F) => [number, string][]
  label: (field: F) => string
  lead?: (shown: number | null) => preact.ComponentChildren
  disabled?: boolean
  onCommit: (next: number) => Promise<unknown>
}) {
  const [draft, setDraft] = useState<number | null>(null)
  const [picks, setPicks] = useState<Picks<F>>({})
  const sent = useRef<number | null>(null)
  const latest = useRef(0)
  const shown = draft ?? byte
  useEffect(() => {
    if (byte !== null) setPicks((held) => (Object.keys(held).length === 0 ? held : {}))
  }, [byte])
  const send = (next: number) => {
    latest.current += 1
    const ticket = latest.current
    sent.current = next
    setDraft(next)
    const settle = () => {
      if (latest.current !== ticket) return
      sent.current = null
      setDraft(null)
    }
    void onCommit(next).then(settle, settle)
  }
  const pick = (field: F, value: number | null) => {
    if (shown !== null) {
      if (value !== null) send(write(sent.current ?? shown, field, value))
      return
    }
    if (value === null) {
      setPicks(withoutPick(picks, field))
      return
    }
    const next = { ...picks, [field]: value }
    if (!allPicked(fields, next)) {
      setPicks(next)
      return
    }
    setPicks({})
    send(withPicks(next, write))
  }
  const chosen = (field: F): string => {
    if (shown !== null) return String(read(shown, field))
    const picked = picks[field]
    return picked === undefined ? '' : String(picked)
  }
  return (
    <>
      {lead?.(shown)}
      {fields.map((field) => (
        <select
          key={field}
          class="sel sm"
          aria-label={label(field)}
          title={label(field)}
          disabled={disabled}
          value={chosen(field)}
          onChange={(e) => {
            const raw = e.currentTarget.value
            pick(field, raw === '' ? null : Number(raw))
          }}
        >
          {shown === null && <option value="">—</option>}
          {options(field).map(([v, text]) => (
            <option key={v} value={String(v)}>
              {text}
            </option>
          ))}
        </select>
      ))}
    </>
  )
}

function ColourChannels({
  colour,
  scope,
  disabled,
  onCommit,
}: {
  colour: number | null
  scope: string
  disabled?: boolean
  onCommit: (next: number) => Promise<unknown>
}) {
  return (
    <ByteSelects
      byte={colour}
      fields={CHANNELS}
      read={colourChannel}
      write={withColourChannel}
      options={(channel) => CHANNEL_LEVELS.map((level) => [level, channelLabel(channel, level)])}
      label={(channel) => `${scope} ${CHANNEL_NAMES[channel]}`}
      lead={(shown) => <span class="fb-swatch" style={{ background: colourCss(shown) }} />}
      disabled={disabled}
      onCommit={onCommit}
    />
  )
}

function InstancePanel({
  short,
  inst,
  refresh,
}: {
  short: number
  inst: InputInstance
  refresh: () => void
}) {
  const a = ADAPTER
  const filter = inst.event_filter.value
  const isButton = inst.instance_type === 1
  const schemeBad = inst.event_scheme.value !== null && !inst.event_scheme_confirmed
  const instanceActive =
    inst.instance_status === null ? null : (inst.instance_status & INSTANCE_ACTIVE) !== 0

  const setInstanceEnabled = (enabled: boolean) => {
    void runOp('instance enabled', () =>
      api.configureInputInstance(a, short, inst.instance_number, { enabled }),
    ).then(refresh)
  }
  const ed1 = inst.feedback.opcode_map === 'ed1'
  const commitFeedback = (raw: string, field: string) => {
    const value = Number(raw)
    if (!Number.isInteger(value) || value < 0 || value > 255) return
    void runOp('feedback config', () =>
      api.configureInputFeedback(a, short, inst.instance_number, { [field]: value }),
    ).then(refresh)
  }
  const commitFeedbackColour = (field: string, value: number) =>
    runOp('feedback colour', () =>
      api.configureInputFeedback(a, short, inst.instance_number, { [field]: value }),
    ).then(refresh)
  const commitTiming = (next: number) =>
    runOp('feedback timing', () =>
      api.configureInputFeedback(a, short, inst.instance_number, { timing: next }),
    ).then(refresh)
  const commitGroup = (raw: string, slot: number) => {
    const trimmed = raw.trim()
    const groups: (number | null)[] = inst.instance_groups.map((g) => g.value ?? null)
    if (trimmed === '' || trimmed === '—') {
      groups[slot] = null
    } else {
      const value = Number(trimmed)
      if (!Number.isInteger(value) || value < 0 || value > 31) return
      groups[slot] = value
    }
    void runOp('instance groups', () =>
      api.configureInputInstance(a, short, inst.instance_number, { instance_groups: groups }),
    ).then(refresh)
  }
  const timerRow = (
    slot: number,
    field: string,
    unitMs: number,
    unit: string,
    title: string,
    tip: string,
    hint?: string,
  ) => (
    <Row k={title} title={tip} hint={hint} prov={inst.timers[slot]}>
      <EditableText
        value={
          inst.timers[slot]?.value === null || inst.timers[slot] === undefined
            ? ''
            : String((inst.timers[slot].value ?? 0) * unitMs)
        }
        placeholder="—"
        inputMode="numeric"
        onCommit={(raw: string) => {
          const v = Number(raw)
          if (!Number.isInteger(v) || v < 0 || (v === 0 && field !== 't_double_ms')) return
          void runOp(field, () =>
            api.configureInputInstance(a, short, inst.instance_number, {
              timers: { [field]: v },
            }),
          ).then(refresh)
        }}
      />
      <span class="unit">{unit}</span>
    </Row>
  )

  const toggleBit = (bit: number) => {
    if (filter === null) return
    const next = filter.slice()
    next[0] = (next[0] ?? 0) ^ (1 << bit)
    void runOp('instance config', () =>
      api.configureInputInstance(a, short, inst.instance_number, { event_filter: next }),
    ).then(refresh)
  }

  return (
    <div class="grid2">
      <Card title="Behaviour">
        <Row
          k="Instance active"
          title="103 Table 16 bit 1, written by ENABLE / DISABLE INSTANCE. A disabled instance answers every query exactly as a live one does and simply never emits an event, which is the only explanation for a button that is present, healthy and silent."
          prov={inst.instance_status === null ? null : undefined}
        >
          {inst.instance_status !== null && (
            <>
              {(inst.instance_status & INSTANCE_ERROR) !== 0 && <Chip cls="err">error</Chip>}
              <span class="mono faint">{hex2(inst.instance_status)}</span>
            </>
          )}
          <TriSwitch on={instanceActive} set={setInstanceEnabled} />
        </Row>
        {inst.resolution !== null && !isButton && (
          <Row
            k="Resolution"
            title="Bits of `inputValue` this instance reports (302/304). Read-only — a property of the sensor, not a setting."
          >
            <span class="mono">{inst.resolution}</span>
            <span class="unit">bit</span>
          </Row>
        )}
        {isButton && (
          <Row
            below
            k="Events sent"
            title="A rule bound to a disabled event can never fire."
            hint="double_press delays every single click by 0.2–2 s"
            prov={inst.event_filter}
          >
            {filter === null ? (
              <span class="faint">—</span>
            ) : (
              <span class="evs">
                {FILTER_BITS.map(({ bit, label }) => (
                  <button
                    key={label}
                    class={`ev ${((filter[0] ?? 0) >> bit) & 1 ? 'on' : 'off'}`}
                    onClick={() => toggleBit(bit)}
                  >
                    {label}
                  </button>
                ))}
              </span>
            )}
          </Row>
        )}
        <Row
          controls
          k="Instance groups"
          title="Group 0 is the Part 332 radio-button option; group 1 the panel set one SELECT frame switches. 0..31; anything else the device discards in silence."
          prov={inst.instance_groups[0]}
        >
          <span class="gsel">
            {inst.instance_groups.map((g, slot) => (
              <EditableText
                key={slot}
                value={g.value === null || g.value === undefined ? '' : String(g.value)}
                placeholder="—"
                inputMode="numeric"
                onCommit={(raw: string) => commitGroup(raw, slot)}
              />
            ))}
          </span>
        </Row>
        <Row
          k="Event scheme"
          title="Scheme 2 is what names the source — short address plus instance number — and it is what commissioning sets. Scheme 0 is the factory default and carries no identity at all, so no rule keyed on this panel can match its events. The device reverts to 0 silently when it loses its short address (103 §9.6.2), which is why the value shown is the read-back and not what we wrote."
          prov={inst.event_scheme}
        >
          <EditableText
            value={inst.event_scheme.value === null ? '' : String(inst.event_scheme.value)}
            placeholder="—"
            inputMode="numeric"
            onCommit={(raw: string) => {
              const v = Number(raw)
              if (!Number.isInteger(v) || v < 0 || v > 4) return
              void runOp('event scheme', () =>
                api.configureInputInstance(a, short, inst.instance_number, { event_scheme: v }),
              ).then(refresh)
            }}
          />
          <span class="unit" />
        </Row>
        <Row
          k="Event priority"
          title="3 is the factory value and where a button belongs. 103 §9.4.1 wants a slot left for the controller's own answers, so a panel at 2 would crowd the backward window."
          hint="2 is refused (422)"
          prov={inst.event_priority}
        >
          <EditableText
            value={inst.event_priority.value === null ? '' : String(inst.event_priority.value)}
            placeholder="—"
            inputMode="numeric"
            onCommit={(raw: string) => {
              const v = Number(raw)
              if (!Number.isInteger(v) || v < 3 || v > 5) return
              void runOp('event priority', () =>
                api.configureInputInstance(a, short, inst.instance_number, { event_priority: v }),
              ).then(refresh)
            }}
          />
          <span class="unit" />
        </Row>
      </Card>

      {isButton && (
      <Card title="Timing">
        {timerRow(
          0,
          't_short_ms',
          20,
          'ms',
          'T_short',
          'Short vs long press boundary, in ms (steps of 20). Lives on the device and is adjustable there (Part 333) — never persisted here, blank until read.',
        )}
        {timerRow(
          1,
          't_double_ms',
          20,
          'ms',
          'T_double',
          'The standard has no way to tell a single click from the first of a double until this window closes.',
          '0 = off (factory); any other value delays every single click',
        )}
        {timerRow(
          2,
          't_repeat_ms',
          20,
          'ms',
          'T_repeat',
          'Long-press repeat interval. A rule that dims with dim_up or dim_down sends one UP or DOWN per repeat, and each frame fades the gear for 200 ms at its own rate; a longer interval makes the dimming pause between repeats.',
        )}
        {timerRow(
          3,
          't_stuck_s',
          1,
          's',
          'T_stuck',
          'How long a held button counts as stuck before the panel reports it, in seconds (5–255). A stuck button is a fault the panel announces, not an event to act on.',
        )}
      </Card>
      )}

      <Card title="Activity">
        <Row k="Events seen" title="Since this controller booted.">
          <span class="mono">{inst.runtime.event_count}</span>
          <span class="unit" />
        </Row>
        <Row
          controls
          k="Last event"
          title="What this instance last sent: our name for the event, then the code the device numbered it with. 103 names an event by its instance type and this code together, so a code no table of ours covers leaves the code standing alone."
        >
          {inst.runtime.last_event !== null && (
            <span class="mono">{inst.runtime.last_event.replace(/_/g, ' ')}</span>
          )}
          {inst.runtime.last_event_info !== null && (
            <span class="mono faint">{eventCode(inst.runtime.last_event_info)}</span>
          )}
          <span class="mono">
            {inst.runtime.last_event_at_ms === null ? '—' : ago(inst.runtime.last_event_at_ms)}
          </span>
          <span class="unit" />
        </Row>
        {carriesInputValue(inst.instance_type_name) && (
          <Row
            k="Input value"
            title="The reading this instance last reported, in the units of its own part — raw, at the resolution above, not a percentage."
          >
            <span class="mono">
              {inst.runtime.input_value === null ? '—' : inst.runtime.input_value}
            </span>
            <span class="unit" />
          </Row>
        )}
      </Card>

      {inst.feedback.present && (
        <Card title="Indicator · Part 332" span2>
          <Row
            controls
            k="Brightness"
            title="Active / inactive brightness live in the panel's NVM; the lit-or-not state is re-asserted by rules after every panel power cycle."
            hint={ed1 ? '2017 opcode map: writes are refused (422)' : undefined}
          >
            <span class="fbctl">
              <EditableText
                value={
                  inst.feedback.active_brightness === null
                    ? ''
                    : String(inst.feedback.active_brightness)
                }
                placeholder="active"
                inputMode="numeric"
                disabled={ed1}
                onCommit={(raw) => commitFeedback(raw, 'active_brightness')}
              />
              <EditableText
                value={
                  inst.feedback.inactive_brightness === null
                    ? ''
                    : String(inst.feedback.inactive_brightness)
                }
                placeholder="inactive"
                inputMode="numeric"
                disabled={ed1}
                onCommit={(raw) => commitFeedback(raw, 'inactive_brightness')}
              />
              {inst.feedback.capability === null ? (
                <span class="faint">capability not read</span>
              ) : (
                (inst.feedback.capability & FB_CAP_BRIGHTNESS) === 0 && (
                  <Chip cls="warn">on/off only</Chip>
                )
              )}
            </span>
          </Row>
          {((inst.feedback.capability ?? 0) & FB_CAP_COLOUR) !== 0 && (
            <Row
              controls
              k="Colour"
              title="332 §9.5.3: two bits a channel, red in bits 1–0, green in 3–2, blue in 5–4, and the two bits above them are ignored. A channel is lit against the strongest of the three, so the three together name the hue and brightness above is what dims it. Nothing lit is not a colour."
              hint={colourHint(ed1, inst.feedback.active_colour, inst.feedback.inactive_colour)}
            >
              <span class="fbctl">
                <ColourChannels
                  colour={inst.feedback.active_colour}
                  scope="active"
                  disabled={ed1}
                  onCommit={(next) => commitFeedbackColour('active_colour', next)}
                />
                <ColourChannels
                  colour={inst.feedback.inactive_colour}
                  scope="inactive"
                  disabled={ed1}
                  onCommit={(next) => commitFeedbackColour('inactive_colour', next)}
                />
              </span>
            </Row>
          )}
          <Row
            controls
            k="Blink"
            title="332 Table 2: the period, how much of it the indicator is active, and how many periods it runs before the panel clears feedbackActive by itself. A full duty cycle that never ends is a steady light, not a blink."
            hint={byteHint(ed1, inst.feedback.timing, 'the blink is one byte: all three before it is sent')}
          >
            <span class="fbctl">
              <ByteSelects
                byte={inst.feedback.timing}
                fields={TIMING_FIELDS}
                read={(byte, field) => decodeTiming(byte)[field]}
                write={(byte, field, value) =>
                  encodeTiming({ ...decodeTiming(byte), [field]: value })
                }
                options={timingOptions}
                label={(field) => field}
                lead={(shown) => (
                  <span class="faint">{shown === null ? '—' : timingText(shown)}</span>
                )}
                disabled={ed1}
                onCommit={commitTiming}
              />
            </span>
          </Row>
          {inst.feedback.capability !== null && (
            <Row
              controls
              k="Declared capability"
              title="What the instance answered to QUERY FEEDBACK CAPABILITY, decoded. Absent from this list is absent on the panel, not absent from the product."
            >
              <span class="chips">
                <BitChips value={inst.feedback.capability} bits={FB_CAPS} />
              </span>
            </Row>
          )}
          {inst.feedback.colour_capability !== null && (
            <Row
              controls
              k="Declared colour capability"
              title="QUERY FEEDBACK COLOUR CAPABILITY, decoded — the corrected opcode map only, since the 2017 edition has no such query."
            >
              <span class="chips">
                <BitChips value={inst.feedback.colour_capability} bits={FB_COLOUR_CAPS} />
              </span>
            </Row>
          )}
        </Card>
      )}
      <InstanceManualConfig short={short} inst={inst} reload={refresh} />
      {schemeBad && (
        <div class="warnbar span2">
          The event scheme reverted on the device: its events no longer name it, so no rule
          keyed on this panel can match them.
        </div>
      )}
    </div>
  )
}

function ButtonRows({ button }: { button: InputButton }) {
  const { firmware, hardware, serial } = button.identity
  const { fallback_armed, controllers_group } = button.presence
  return (
    <>
      <Row k="Firmware">
        <span class="mono">{firmware ?? '—'}</span>
        <span class="unit" />
      </Row>
      <Row k="Board">
        <span class="mono">{hardware ?? '—'}</span>
        <span class="unit" />
      </Row>
      <Row controls k="Serial number">
        <span class="mono">{serialText(serial)}</span>
      </Row>
      <Row
        controls
        k="Without the controller"
        title="The button's own application controller, bit 3 of its status byte. While it is enabled the button does its keys' actions itself when no controller answers."
        hint={fallback_armed === false ? 'its application controller is disabled' : undefined}
      >
        {fallback_armed === null ? (
          <span class="faint">not read</span>
        ) : (
          <Chip cls={fallback_armed ? 'ok' : 'warn'}>{fallback_armed ? 'acts itself' : 'only sends events'}</Chip>
        )}
      </Row>
      <Row
        k="Controllers' group"
        title="The device group that only controllers belong to. This controller is in it, so a button that asks the group after a press gets an answer."
      >
        <span class="mono">{controllers_group ?? '—'}</span>
        <span class="unit" />
      </Row>
    </>
  )
}

export function InputDeviceDetailScreen({
  short,
  instance,
}: {
  short: number
  instance?: string
}) {
  const { data: d, reload } = useLive<InputDeviceDetail>(
    () => api.inputDevice(ADAPTER, short),
    ['input'],
    { deps: [short] },
  )
  const { buttons, reload: reloadButtons } = useButtons(d ? [d] : [])
  const afterScan = () => Promise.all([reload(), reloadButtons()])
  const [armed, confirmTap] = useConfirmTap<'forget'>()
  const cluster = useClusterDevice()
  if (!d) return <div class="empty">Loading control device SA {pad2(short)}…</div>
  registerDeviceNow(d.now_ms)

  const tab = instance !== undefined ? Number(instance) : (d.instances[0]?.instance_number ?? 0)
  const active = d.instances.find((i) => i.instance_number === tab) ?? d.instances[0]
  const button = buttons.get(d.short_address)
  const now = deviceNow()
  const settling =
    d.nvm_settling_until_ms !== null && now !== null && d.nvm_settling_until_ms > now

  return (
    <div class="input-devices">
      <div class="crumbs">
        <a href="#/">Adapter {ADAPTER}</a> / <a href="#/input-devices">Input devices</a> / SA{' '}
        {pad2(short)}
      </div>

      <div class="head">
        <span class="h1-wrap" title="Click to rename">
          <EditableName
            cls={`h1-edit${d.name ? '' : ' name-faint'}`}
            value={d.name ?? ''}
            placeholder="— unnamed"
            onCommit={(raw) =>
              void mutate(
                'Rename input device',
                () =>
                  api.patchInputDevice(ADAPTER, short, {
                    name: raw.trim() === '' ? null : raw.trim(),
                  }),
                reload,
              )
            }
          />
          <span class="pencil">✎</span>
        </span>
        <Badge cls="addr">SA {pad2(short)}</Badge>
        {d.product === 'db4b' && <Badge>DB4B</Badge>}
        <Badge>{d.instance_count} instances</Badge>
        <InputState device={d} button={button} />
        <span class="spacer" />
        <button
          class="btn"
          title="Re-read every control device on the segment. Table 14/15 bytes are volatile and never persisted, so they are blank after a reboot until this runs."
          onClick={() =>
            void runOp('input scan', () => api.scanInputDevices(ADAPTER)).then(afterScan)
          }
        >
          ⌕ Scan
        </button>
        <button
          class="btn"
          onClick={() =>
            void runOp('identify', () => api.identifyInputDevice(ADAPTER, short)).then(reload)
          }
        >
          ⚲ Identify
        </button>
        <button
          class={armed ? 'btn sure' : 'btn ghost danger'}
          title="Forget this device's record. It stays on the bus and the next scan finds it again."
          onClick={() =>
            confirmTap('forget', () => {
              void mutate('Forget input device', () => api.forgetInputDevice(ADAPTER, short), () => {
                notify(`SA ${pad2(short)} forgotten`, 'succeeded')
                nav('/input-devices')
              })
            })
          }
        >
          {armed ? 'Sure?' : 'Forget'}
        </button>
      </div>

      {settling && (
        <div class="warnbar">
          Settings settling — a config written in the last 30 s may not survive a power cycle
          yet.
        </div>
      )}

      <div class="grid2">
        <Card title="Information">
          <Row k="Short address">
            <span class="mono">{pad2(short)}</span>
            <span class="unit" />
          </Row>
          <Row
            k="Version"
            title="The Part 103 version the device implements, IEC 62386-101 §4.2 encoded."
          >
            {d.version_number !== null ? (
              <>
                <span class="mono">{daliVersion(d.version_number)}</span>
                <span class="raw">{hex2(d.version_number)}</span>
              </>
            ) : (
              <span class="faint">—</span>
            )}
            <span class="unit" />
          </Row>
          {button && <ButtonRows button={button} />}
          <Row
            k="Last seen"
            title="When this device last answered or sent an event. Presence is a runtime fact and deliberately not persisted, so a restart and the start of a scan blank it."
          >
            <span class="mono">
              {d.last_seen_ms !== null ? ago(d.last_seen_ms) : 'not seen'}
            </span>
            <span class="unit" />
          </Row>
          <Row k="Last event">
            <span class="mono">
              {d.last_event_at_ms !== null ? ago(d.last_event_at_ms) : '—'}
            </span>
            <span class="unit" />
          </Row>
          <Row
            controls
            k="Notes"
            title="Ours, not the device's: 48 bytes in the controller's own record, refused above that. It survives a reboot and is dropped when the device is forgotten."
            hint="48 bytes; a Cyrillic letter is two"
          >
            <EditableText
              cls="inp notes-in"
              value={d.notes ?? ''}
              placeholder="—"
              inputMode="text"
              onCommit={(raw) => {
                const text = raw.trim()
                void mutate(
                  'Notes',
                  () => api.patchInputDevice(ADAPTER, short, { notes: text === '' ? null : text }),
                  reload,
                )
              }}
            />
          </Row>
          <Row
            k="Home Assistant"
            title="Per-device opt-in. The global switch lives in Settings · Home Assistant."
          >
            <Switch
              on={d.ha_expose}
              onToggle={() =>
                void mutate(
                  'Home Assistant exposure',
                  () => api.patchInputDevice(ADAPTER, short, { ha_expose: !d.ha_expose }),
                  reload,
                )
              }
            />
          </Row>
          {haDeviceShown(cluster, [d.ha_device]) && (
            <Row
              controls
              k="HA device"
              title="Where Home Assistant shows this device's entities: under this controller's device or under the cluster's."
              hint={haDeviceReason(cluster) ?? undefined}
            >
              <HaDeviceChoice
                value={d.ha_device}
                cluster={cluster}
                onPick={(next) =>
                  void mutate('HA device', () => api.patchInputDevice(ADAPTER, short, { ha_device: next }), reload)
                }
              />
            </Row>
          )}
        </Card>

        <Card title="What the device declares">
          {d.device_capabilities === null && (
            <div class="empty">
              {d.device_status === null ? (
                <>
                  Nothing read since boot. Every byte in this card is volatile by
                  construction — 103 Table 15 moves when another master enables the
                  application and a mains cycle sets <i>power cycle seen</i>, so it
                  is never persisted and reads blank after every reboot. Run a scan
                  to fill it.
                </>
              ) : (
                <>
                  Only the status is read since boot: the controller asks a button for
                  it once a minute. Run a scan to read the rest.
                </>
              )}
              <div class="emptyact">
                <button
                  class="btn"
                  onClick={() =>
                    void runOp('input scan', () => api.scanInputDevices(ADAPTER)).then(afterScan)
                  }
                >
                  ⌕ Scan
                </button>
              </div>
            </div>
          )}
          {(d.device_capabilities !== null || d.device_status !== null) && (
            <>
              {d.device_capabilities !== null && (
                <Row
                  controls
                  k="Capabilities"
                  title="103 Table 14, answered to QUERY DEVICE CAPABILITIES. Read-only — the device declares these, a controller cannot set them."
                >
                  <span class="chips">
                    <BitChips value={d.device_capabilities} bits={DEV_CAPS} />
                  </span>
                </Row>
              )}
              {d.device_status !== null && (
                <Row
                  controls
                  k="Status"
                  title="103 Table 15. Volatile by construction, never persisted — blank after a reboot until the next scan or, for a DB4B, its first answer."
                >
                  <span class="chips">
                    <BitChips value={d.device_status} bits={DEV_STATUS} />
                  </span>
                </Row>
              )}
              {hasApplicationController(d) && (
                <ApplicationControllerRow
                  short={short}
                  active={
                    d.device_status === null
                      ? null
                      : (d.device_status & STATUS_APPLICATION_ACTIVE) !== 0
                  }
                  redundancyPeer={d.redundancy_peer}
                  reload={reload}
                />
              )}
              <DeviceManualConfig short={short} d={d} reload={reload} />
            </>
          )}
        </Card>
      </div>

      {d.instances.length > 0 && (
        <>
          <div class="ptabs">
            {d.instances.map((i) => (
              <a
                key={i.instance_number}
                class={`ptab${i.instance_number === active?.instance_number ? ' active' : ''}`}
                href={`#/input-devices/${short}/${i.instance_number}`}
              >
                {i.instance_type_name ?? `type ${i.instance_type ?? '?'}`}
                <span class="hint">#{i.instance_number}</span>
              </a>
            ))}
          </div>
          <div class="ptabline" />
          {active && (
            <InstancePanel
              key={active.instance_number}
              short={short}
              inst={active}
              refresh={reload}
            />
          )}
        </>
      )}
    </div>
  )
}
