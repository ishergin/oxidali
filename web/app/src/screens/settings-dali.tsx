import { api } from '../api/client'
import type { BusUnitSetter } from '../api/types'
import { Loaded } from '../components/loaded'
import { Notice } from '../components/notice'
import { NumberText } from '../components/number-text'
import { Switch } from '../components/switch'
import { Card, FieldRow } from '../components/ui'
import { hex6 } from '../format'
import { SHORT_ADDRESSES, typedOptional } from '../typed'
import { SettingsActions, useFieldSettings } from './field-settings'

const SET_BY: Record<BusUnitSetter, { chip: string; text: string }> = {
  wire: { chip: 'chip info', text: 'set by the wire' },
  operator: { chip: 'chip muted', text: 'set by an operator' },
  redundancy: { chip: 'chip muted', text: 'set by redundancy' },
  controller: { chip: 'chip muted', text: 'set by this controller' },
}

function SetBy({ by }: { by: BusUnitSetter | null }) {
  if (by === null) return null
  const { chip, text } = SET_BY[by] ?? { chip: 'chip muted', text: `set by ${by}` }
  return <span class={chip}>{text}</span>
}

export function SettingsDali() {
  const { shown: s, error, edit, leaveBar, actions } = useFieldSettings(
    'DALI settings',
    api.daliSettings,
    api.patchDaliSettings,
  )

  const { busy } = actions
  if (!s) return <Loaded what="the DALI settings" data={s} error={error} />

  return (
    <Loaded what="the DALI settings" data={s} error={error}>
      <div class="head">
        <h1>DALI</h1>
        <span class="sub">
          How this controller drives the bus. One record for the installation; a fixture that
          needs an exception carries it on its own device card.
        </span>
        <SettingsActions {...actions} />
      </div>

      <Card title="Colour">
        <FieldRow
          label="Restore DT8 auto activation"
          hint="When a read finds a gear's Automatic Activation bit clear, put it back before the next colour write. Without it the write is accepted and the colour never moves."
        >
          <Switch label="Restore DT8 auto activation"
            disabled={busy}
            on={s.dt8_auto_activation_repair}
            onToggle={() =>
              edit({ dt8_auto_activation_repair: !s.dt8_auto_activation_repair })
            }
          />
        </FieldRow>
        <FieldRow
          label="Assert RGBWAF channel control"
          hint="Before a colour write on a six-channel gear, put the control byte into normalised colour control with the driven channels unlinked. Unlike the restore above this chooses a value — the standard's own power-up state has every write ignored."
        >
          <Switch label="Assert RGBWAF channel control"
            disabled={busy}
            on={s.dt8_rgbwaf_control_assert}
            onToggle={() =>
              edit({ dt8_rgbwaf_control_assert: !s.dt8_rgbwaf_control_assert })
            }
          />
        </FieldRow>
      </Card>

      <Card title="Application controller">
        <FieldRow
          label="Active"
          hint="103 §9.9.1 applicationActive: off = this controller puts no forward frame on the wire — the standard's standby state. Another controller's ENABLE/DISABLE pair flips it too."
        >
          <SetBy by={s.set_by.application_active} />
          <Switch label="Active"
            disabled={busy}
            on={s.application_active}
            onToggle={() => edit({ application_active: !s.application_active })}
          />
        </FieldRow>
        <FieldRow
          label="Device short address"
          hint="Our own control-device address (0–63, empty = none). Without one, only broadcast ENABLE/DISABLE reaches us. It may not be the redundancy peer's."
        >
          <SetBy by={s.set_by.device_short_address} />
          <NumberText
            label="Device short address"
            disabled={busy}
            value={s.device_short_address}
            placeholder="—"
            read={(raw) => typedOptional(raw, SHORT_ADDRESSES)}
            change={(device_short_address) => edit({ device_short_address })}
          />
        </FieldRow>
        <FieldRow
          label="Power cycle notification"
          hint="103 §9.12.2: after each boot, announce this controller with POWER NOTIFICATION. Off by default; another controller's ENABLE turns it on too."
        >
          <SetBy by={s.set_by.power_cycle_notification} />
          <Switch label="Power cycle notification"
            disabled={busy}
            on={s.power_cycle_notification}
            onToggle={() =>
              edit({ power_cycle_notification: !s.power_cycle_notification })
            }
          />
        </FieldRow>
        <FieldRow
          label="Random address"
          hint="Drawn when another controller sends RANDOMISE; its address search finds this controller by it."
        >
          <SetBy by={s.set_by.random_address} />
          <span class="mono">{hex6(s.random_address)}</span>
        </FieldRow>
        <FieldRow
          label="Device groups"
          hint="The control-device groups this controller is in (0–31). Another controller adds it to them; the one its DB4B buttons ask it joins itself."
        >
          <SetBy by={s.set_by.device_groups} />
          <span class="mono">
            {s.device_groups.length === 0 ? 'none' : s.device_groups.join(', ')}
          </span>
        </FieldRow>
        <FieldRow
          label="Operating mode"
          hint="0 is the standard's own mode; only another controller changes it."
        >
          <SetBy by={s.set_by.operating_mode} />
          <span class="mono">{s.operating_mode}</span>
        </FieldRow>
      </Card>

      {!s.application_active && (
        <Notice tone="warning">
          Passive: every wire command is refused as controller_passive — buttons,
          schedules and the poller all stop moving light until this is on again.
        </Notice>
      )}

      {!s.dt8_auto_activation_repair && (
        <Notice tone="warning">
          Off: a gear found with the bit clear keeps accepting colour writes that do
          nothing. IEC 62386-209 makes that bit's power-up value <em>set</em>, so leaving
          this on restores the standard's own default rather than imposing one — turn it
          off only for a fixture that stores the byte permanently.
        </Notice>
      )}
      {!s.dt8_rgbwaf_control_assert && (
        <Notice tone="warning">
          Off: a gear whose channels are linked keeps ignoring the colour levels every
          write stages — the standard's own power-up state. Turn this off only for an
          installation whose RGBWAF linkage someone configured deliberately.
        </Notice>
      )}
      {leaveBar}
    </Loaded>
  )
}
