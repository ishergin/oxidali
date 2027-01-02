import { api } from '../api/client'
import type { DisplayPage } from '../api/types'
import { Chips, ChipSet } from '../components/chips'
import { Loaded } from '../components/loaded'
import { FieldError } from '../components/notice'
import { NumberText } from '../components/number-text'
import type { Choice } from '../components/options'
import { Switch } from '../components/switch'
import { Card, FieldRow } from '../components/ui'
import { hex2 } from '../format'
import { SettingsActions, useFieldSettings } from './field-settings'
import {
  DISPLAY_PAGES,
  SCREENSAVER_OFF_S,
  typedScreensaver,
  withPageToggled,
} from './display-settings'

const ADDRESSES: readonly Choice<number>[] = [0x3c, 0x3d].map((address) => [address, hex2(address)])
const PAGE_SELECTION = { key: 'pages', order: DISPLAY_PAGES } as const

const TURNS: readonly Choice<number>[] = [0, 180].map((turn) => [turn, `${turn}°`])

const PAGE_SECONDS = 5

const PAGE_LABEL: Record<DisplayPage, string> = {
  summary: 'Summary',
  network: 'Network',
  bus: 'Bus',
  activity: 'Activity',
}

const PAGE_SHOWS: Record<DisplayPage, string> = {
  summary: 'address, devices, bus, HCL, services, last input, live action',
  network: 'IP, role, uptime, time sync, MQTT, WebSocket clients, flash save state',
  bus: 'bus verdict, frames and foreign frames per minute, wire load, poller, gear counts, load histogram',
  activity: 'running operation, last action with its source and age, last input event, HCL',
}

const PAGES: readonly Choice<DisplayPage>[] = DISPLAY_PAGES.map((page) => [page, PAGE_LABEL[page]])

const SCREENSAVER_PRESETS: readonly Choice<number>[] = [
  [SCREENSAVER_OFF_S, 'Off'],
  [60, '1 min'],
  [300, '5 min'],
  [900, '15 min'],
  [3600, '1 h'],
]

const pagesHint = (
  <>
    At least one. The panel shows each selected page for {PAGE_SECONDS} s, always in this order;
    with one page it stays put.
    {DISPLAY_PAGES.map((p) => (
      <span key={p}>
        {' '}
        <b>{PAGE_LABEL[p]}</b>: {PAGE_SHOWS[p]}.
      </span>
    ))}
  </>
)

export function SettingsDisplay() {
  const { shown: s, error, edit, leaveBar, actions } = useFieldSettings(
    'Display settings',
    api.displaySettings,
    api.patchDisplaySettings,
    PAGE_SELECTION,
  )

  const { busy } = actions
  if (!s) return <Loaded what="the display settings" data={s} error={error} />
  const pagesEmpty = s.pages.length === 0

  return (
    <Loaded what="the display settings" data={s} error={error}>
      <div class="head">
        <h1>Display</h1>
        <span class="sub">
          The OLED status panel on the controller: whether it is lit, how it is wired and
          mounted, and which pages it turns through.
        </span>
        <SettingsActions {...actions} blocked={pagesEmpty} />
      </div>

      <Card title="Panel">
        <FieldRow
          label="Enabled"
          hint="On by default. Off powers the panel down and draws nothing; the controller keeps running."
        >
          <Switch label="Enabled" disabled={busy} on={s.enabled} onToggle={() => edit({ enabled: !s.enabled })} />
        </FieldRow>

        <FieldRow
          label="I2C address"
          hint="The two SSD1306 addresses; the jumper on the panel module decides which one it answers. The wrong one leaves the panel blank."
        >
          <Chips label="I2C address" choices={ADDRESSES} on={s.i2c_address} disabled={busy} pick={(i2c_address) => edit({ i2c_address })} />
        </FieldRow>

        <FieldRow
          label="Rotation"
          hint="180° for a panel mounted upside down on the rail. Portrait is not offered: the 21-column summary does not fit a panel 64 pixels wide."
        >
          <Chips label="Rotation" choices={TURNS} on={s.rotation_deg} disabled={busy} pick={(rotation_deg) => edit({ rotation_deg })} />
        </FieldRow>

        <FieldRow
          label="Screensaver"
          hint="Off, or 10 s … 24 h. After this long with nothing new to show the panel powers down; a new action other than an HCL step or a background read, a button or slider, an operation, a failure or a live fault (link down, bus alarm, faulty gear) wakes it."
        >
          <Chips
            label="Screensaver"
            choices={SCREENSAVER_PRESETS}
            on={s.screensaver_timeout_s}
            disabled={busy}
            pick={(screensaver_timeout_s) => edit({ screensaver_timeout_s })}
          />
          <NumberText
            label="Screensaver, seconds"
            disabled={busy}
            value={s.screensaver_timeout_s}
            read={typedScreensaver}
            change={(screensaver_timeout_s) => edit({ screensaver_timeout_s })}
          />
          <span class="unit">s</span>
        </FieldRow>
      </Card>

      <Card title="Pages">
        <FieldRow label="Pages" hint={pagesHint}>
          <ChipSet label="Pages" choices={PAGES} on={s.pages} disabled={busy} toggle={(page) => edit({ pages: withPageToggled(s.pages, page) })} />
          {pagesEmpty ? <FieldError>Pick at least one page.</FieldError> : null}
        </FieldRow>

        <FieldRow
          label="Page time"
          hint="How long each page holds the panel before the next one. Not configurable."
        >
          <span class="unit">{PAGE_SECONDS} s</span>
        </FieldRow>
      </Card>
      {leaveBar}
    </Loaded>
  )
}
