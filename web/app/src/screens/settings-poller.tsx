import { api } from '../api/client'
import type { AttributeGroup } from '../api/types'
import { Chips, ChipSet } from '../components/chips'
import { notifyPollerSettingsChanged } from '../observation'
import { Loaded } from '../components/loaded'
import { FieldError, Notice } from '../components/notice'
import { NumberText } from '../components/number-text'
import type { Choice } from '../components/options'
import { Switch } from '../components/switch'
import { Card, FieldRow } from '../components/ui'
import { typedNumber } from '../typed'
import { SettingsActions, useFieldSettings } from './field-settings'
import { POLLER_GROUPS, POLLER_GROUP_LABEL, withGroupToggled } from './poller-groups'

const INTERVAL_MS = { min: 200, max: 3_600_000 }
const GROUP_SELECTION = { key: 'attribute_groups_default', order: POLLER_GROUPS } as const

const PRESETS: readonly Choice<number>[] = [
  [1000, '1 s'],
  [5000, '5 s'],
  [30_000, '30 s'],
  [300_000, '5 min'],
]

const GROUPS: readonly Choice<(typeof POLLER_GROUPS)[number]>[] = POLLER_GROUPS.map((group) => [group, POLLER_GROUP_LABEL[group]])

export function SettingsPoller() {
  const { shown: s, error, edit, leaveBar, actions } = useFieldSettings(
    'Poller settings',
    api.pollerSettings,
    api.patchPollerSettings,
    GROUP_SELECTION,
    notifyPollerSettingsChanged,
  )

  const { busy } = actions
  if (!s) return <Loaded what="the poller settings" data={s} error={error} />
  const groupsEmpty = s.attribute_groups_default.length === 0

  const toggleGroup = (g: AttributeGroup) =>
    edit({ attribute_groups_default: withGroupToggled(s.attribute_groups_default, g, POLLER_GROUPS) })

  return (
    <Loaded what="the poller settings" data={s} error={error}>
      <div class="head">
        <h1>Poller</h1>
        <span class="sub">
          Background attribute reads that keep registry runtime state fresh without manual
          requests.
        </span>
        <SettingsActions {...actions} blocked={groupsEmpty} />
      </div>

      <Notice tone="warning">
        The poller re-reads every known device on a fixed interval. On a busy
        DALI bus that traffic competes with commands and with any foreign
        master — start slow and widen only if the readings lag.
      </Notice>

      <Card title="Cycle">
        <FieldRow
          label="Enabled"
          hint="Off by default; while this is off nothing is polled but what the two watches below ask."
        >
          <Switch label="Enabled" disabled={busy} on={s.enabled} onToggle={() => edit({ enabled: !s.enabled })} />
        </FieldRow>

        <FieldRow
          label="Power-cycle watch"
          hint="Off by default. Asks the bus at least once a minute, poller on or off, whether any gear lost power; a yes reads every device's status once, so the controller forgets the levels a power cut reset."
        >
          <Switch label="Power-cycle watch"
            disabled={busy}
            on={s.power_cycle_watch}
            onToggle={() => edit({ power_cycle_watch: !s.power_cycle_watch })}
          />
        </FieldRow>

        <FieldRow
          label="DB4B button watch"
          hint="On by default. Asks each DB4B button once a minute, poller on or off, whether it is there. While this is off only a scan notices a button that is gone, and after a restart every button reads not seen until a scan or a press."
        >
          <Switch label="DB4B button watch" disabled={busy} on={s.button_watch} onToggle={() => edit({ button_watch: !s.button_watch })} />
        </FieldRow>

        <FieldRow label="Interval" hint={`${INTERVAL_MS.min} ms … 1 h between cycles.`}>
          <Chips label="Interval" choices={PRESETS} on={s.interval_ms} disabled={busy} pick={(interval_ms) => edit({ interval_ms })} />
          <NumberText
            label="Interval, ms"
            wide
            disabled={busy}
            value={s.interval_ms}
            read={(raw) => typedNumber(raw, INTERVAL_MS)}
            change={(interval_ms) => edit({ interval_ms })}
          />
          <span class="unit">ms</span>
        </FieldRow>

        <FieldRow
          label="Wire share"
          hint="Background polling never takes more than a quarter of bus time, so an expensive read makes its own period longer. Not configurable."
        >
          <span class="unit">&le; 25 %</span>
        </FieldRow>
      </Card>

      <Card title="What is read">
        <FieldRow
          label="Attribute groups"
          hint="Choose at least one group. DT7 switching applies only to gear that declares it. Banks 0 and 1 are never polled. Parts 252 and 253 have separate switches below."
        >
          <ChipSet label="Attribute groups" choices={GROUPS} on={s.attribute_groups_default} disabled={busy} toggle={toggleGroup} />
          {groupsEmpty ? <FieldError>Pick at least one attribute group.</FieldError> : null}
        </FieldRow>

        <FieldRow
          label="Add DT8 colour"
          hint="Adds the colour group for gear whose effective type is DT8, without asking it of anything else."
        >
          <Switch label="Add DT8 colour"
            disabled={busy}
            on={s.include_dt8_color}
            onToggle={() => edit({ include_dt8_color: !s.include_dt8_color })}
          />
        </FieldRow>

        <FieldRow
          label="Read energy banks"
          hint="DiiA Part 252 banks 202/203/204, and only for gear that declared device type 51. The gear promises one refresh per 30 s, so power is read no faster than that and the accumulating counters far more rarely."
        >
          <Switch label="Read energy banks"
            disabled={busy}
            on={s.include_energy}
            onToggle={() => edit({ include_energy: !s.include_energy })}
          />
        </FieldRow>

        <FieldRow
          label="Read diagnostics banks"
          hint="DiiA Part 253 banks 205/206/207, for gear that declared device type 52. Dearer than the energy banks — 26 and 30 locations — so it is spaced further apart."
        >
          <Switch label="Read diagnostics banks"
            disabled={busy}
            on={s.include_diagnostics}
            onToggle={() => edit({ include_diagnostics: !s.include_diagnostics })}
          />
        </FieldRow>

        <FieldRow
          label="Skip unbound devices"
          hint="A device no virtual lamp is bound to has no reader, so polling it only costs bus time."
        >
          <Switch label="Skip unbound devices"
            disabled={busy}
            on={s.skip_unbound_virtual_lamps}
            onToggle={() =>
              edit({ skip_unbound_virtual_lamps: !s.skip_unbound_virtual_lamps })
            }
          />
        </FieldRow>
      </Card>
      {leaveBar}
    </Loaded>
  )
}
