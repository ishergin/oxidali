import { useEffect, useState } from 'preact/hooks'
import { api } from '../api/client'
import type { PhysicalDeviceSummary, Policies, PolicyException } from '../api/types'
import { Loaded } from '../components/loaded'
import { Notice } from '../components/notice'
import { NumberText } from '../components/number-text'
import { RemoveRow } from '../components/remove-row'
import { Select } from '../components/select'
import { SureButton } from '../components/sure-button'
import { Switch } from '../components/switch'
import { Card, FieldRow, useConfirmTap } from '../components/ui'
import { ADAPTER, pad2 } from '../format'
import { usePoll, useSettingsDraft } from '../hooks'
import { runOp } from '../toast'
import { LEVELS, typedOptional } from '../typed'
import { SettingsActions } from './field-settings'
import { useLeaveGuard } from './leave-guard'
import {
  exceptionKey,
  policyOnScreen,
  policyPatch,
  sendOnFreshRead,
  sortedExceptions,
  withEdit,
  type PolicyEdits,
  type PolicyFields,
} from './policies-patch'

const MAX_POLICY_EXCEPTIONS = 32

const deviceChoice = ({ short_address, name }: PhysicalDeviceSummary) =>
  [short_address, `SA ${pad2(short_address)}${name ? ` · ${name}` : ''}`] as const

function ExceptionsCard({
  policy,
  devices,
  busy,
  onChange,
}: {
  policy: Policies
  devices: PhysicalDeviceSummary[]
  busy: boolean
  onChange: (exceptions: PolicyException[]) => void
}) {
  const excepted = new Set(policy.exceptions.map(exceptionKey))
  const nameOf = (e: PolicyException) =>
    e.adapter_id === ADAPTER ? devices.find((d) => d.short_address === e.short_address) : undefined
  const candidates = devices.filter(
    (d) => !excepted.has(exceptionKey({ adapter_id: ADAPTER, short_address: d.short_address })),
  )
  const full = policy.exceptions.length >= MAX_POLICY_EXCEPTIONS
  return (
    <Card title="Exceptions">
      {policy.exceptions.map((e) => {
        const device = nameOf(e)
        return (
          <FieldRow
            key={exceptionKey(e)}
            label={`SA ${pad2(e.short_address)}`}
            hint={device ? device.name || '— unnamed' : 'No device at this address'}
          >
            <RemoveRow
              label={`Take SA ${pad2(e.short_address)} off the exceptions`}
              disabled={busy}
              remove={() =>
                onChange(policy.exceptions.filter((x) => exceptionKey(x) !== exceptionKey(e)))
              }
            />
          </FieldRow>
        )
      })}
      <FieldRow
        label="Except a device"
        hint={
          'The policy writes nothing to it, and an apply names it as skipped. The entry ' +
          'follows the device to a new address and leaves with it when the device is ' +
          `forgotten. At most ${MAX_POLICY_EXCEPTIONS}.`
        }
      >
        <Select<number | null>
          small
          label="Except a device"
          value={null}
          disabled={busy || full || candidates.length === 0}
          choices={[[null, 'device…'], ...candidates.map(deviceChoice)]}
          pick={(short) => short !== null && onChange(sortedExceptions([...policy.exceptions, { adapter_id: ADAPTER, short_address: short }]))}
        />
      </FieldRow>
    </Card>
  )
}

export function PoliciesScreen() {
  const { data, error, busy, save } = useSettingsDraft(api.policies)
  const { data: list } = usePoll(() => api.physicalDevices(ADAPTER))
  const [edits, setEdits] = useState<PolicyEdits | null>(null)
  const [writing, setWriting] = useState(false)
  const [armed, tap] = useConfirmTap<'apply'>()
  useEffect(() => {
    if (data) setEdits((now) => now && withEdit(now, {}, data))
  }, [data])
  const dirty = edits && data ? Object.keys(policyPatch(edits, data)).length : 0
  const discard = () => setEdits(null)
  const [, leaveBar] = useLeaveGuard(dirty > 0 ? 'A change to the policies' : null, discard)

  if (!data) return <Loaded what="the policies" data={data} error={error} />
  const s = policyOnScreen(edits ?? {}, data)
  const edit = (change: Partial<PolicyFields>) => {
    if (!busy) setEdits((now) => withEdit(now ?? {}, change, data))
  }

  const apply = () =>
    void save('Policies', async () => {
      const saved = await sendOnFreshRead(edits ?? {}, api.policies, api.patchPolicies)
      discard()
      return saved
    })

  const writeToAll = async () => {
    setWriting(true)
    try {
      await runOp('Apply policy to every device', api.policiesApply)
    } finally {
      setWriting(false)
    }
  }

  const level = (label: string, value: number | null, set: (n: number | null) => void) => (
    <NumberText wide label={label} disabled={busy} value={value} placeholder="unmanaged" read={(raw) => typedOptional(raw, LEVELS)} change={set} />
  )

  return (
    <Loaded what="the policies" data={data} error={error}>
      <div class="head">
        <h1>Policies</h1>
        <span class="sub">
          What a luminaire does when the bus falls silent or mains returns. These are the
          gear's own NVM variables, not settings of ours.
        </span>
        <SettingsActions busy={busy} dirty={dirty} discard={discard} apply={apply} />
      </div>

      <Card title="Fallback levels">
        <FieldRow
          label="System failure level"
          hint="Where the gear goes when the bus has been silent for more than 500 ms (102 §9.12). Empty = unmanaged: this controller writes it on no device. 0–254."
        >
          {level('System failure level', s.system_failure_level, (n) => edit({ system_failure_level: n }))}
        </FieldRow>
        <FieldRow
          label="Power-on level"
          hint="Where the gear goes when mains returns. Empty = unmanaged. 0–254."
        >
          {level('Power-on level', s.power_on_level, (n) => edit({ power_on_level: n }))}
        </FieldRow>
        <FieldRow
          label="Write to a device as it is discovered"
          hint="Otherwise the policy reaches a device only when you apply it below."
        >
          <Switch label="Write to a device as it is discovered"
            disabled={busy}
            on={s.apply_on_discovery}
            onToggle={() => edit({ apply_on_discovery: !s.apply_on_discovery })}
          />
        </FieldRow>
      </Card>

      <ExceptionsCard
        busy={busy}
        policy={s}
        devices={list?.physical_devices ?? []}
        onChange={(exceptions) => edit({ exceptions })}
      />

      <Card title="Write it to the installation">
        <FieldRow
          label="Every known device"
          hint="One write per device, paced, skipping the exceptions. A device that confirms nothing costs one timeout and is reported — silence from a gear the registry believes is present is a fault worth seeing."
        >
          <SureButton
            word={writing ? 'Writing to devices…' : 'Apply to all'}
            removes={false}
            sure={armed !== null}
            disabled={busy || writing || dirty > 0 || !data.manages_anything}
            tap={() => tap('apply', () => void writeToAll())}
          />
        </FieldRow>
      </Card>

      {!data.manages_anything && (
        <Notice tone="warning">
          Nothing is managed, so there is nothing to write. IEC 62386-102 defaults both
          variables to <span class="mono">0xFE</span> — full brightness — so an installation
          that has never been asked goes to 100 % when the bus dies or the power returns.
        </Notice>
      )}
      {dirty > 0 && (
        <Notice tone="warning">
          Save your changes before using Apply to all. Each write uses the saved policy.
        </Notice>
      )}
      {leaveBar}
    </Loaded>
  )
}
