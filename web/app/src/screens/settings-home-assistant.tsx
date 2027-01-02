import type { ComponentChildren } from 'preact'
import { useEffect, useState } from 'preact/hooks'
import { api, controllerRole } from '../api/client'
import type { ClusterOwn, HomeAssistantSettings } from '../api/types'
import { Chips } from '../components/chips'
import { useClusterStatus } from '../cluster-feed'
import { Loaded } from '../components/loaded'
import { NumberText } from '../components/number-text'
import type { Choice } from '../components/options'
import { Switch } from '../components/switch'
import { Card, EditableText, FieldRow } from '../components/ui'
import { ADAPTER, opEnd } from '../format'
import { useSettingsDraft } from '../hooks'
import { notify, notifyNotKnown, notifyStartFailure, trackOp } from '../toast'
import { PORTS, typedNumber } from '../typed'
import { Dim, StandbyBanner, VerdictChip, usePeerUrl } from './cluster-shared'
import { sendFieldsOnFreshRead, withoutSent } from './field-edits'
import { SettingsActions } from './field-settings'
import { HaDeviceChoice } from './ha-device'
import { SETTINGS_DRAFT, useLeaveGuard } from './leave-guard'
import {
  type HaEdits,
  type HaPatch,
  type HaRead,
  type HaShown,
  type ShowClusterRow,
  NEW_ENTITIES_HINT,
  SCENE_SELECT_HINT,
  haDeviceRow,
  haEdit,
  haOnRead,
  haPatch,
  haShown,
  haSplit,
  haUnsavedLine,
  haWithoutCluster,
  haWritable,
  ownPublisherLine,
  showClusterRow,
} from './home-assistant-view'

const MAX_HOST = 64
const MAX_USERNAME = 32
const MAX_PASSWORD = 48
const MAX_PREFIX = 32
const MAX_CONTROLLER_ID = 32

const TOPIC_SAFE = /^[A-Za-z0-9_-]+$/

const STANDBY_TEXT =
  'This board is the standby of its pair: the Home Assistant settings come from the active board and are replaced every 30 s.'

type Edit = (change: HaEdits) => void

interface FormProps {
  s: HaShown
  edit: Edit
  readOnly: boolean
}

function Integration({ s, data, edit, readOnly }: FormProps & { data: HomeAssistantSettings }) {
  return (
    <Card title="Integration">
      <FieldRow
        label="Enabled"
        hint="Off by default. Nothing is announced to Home Assistant while this is off."
      >
        <Switch label="Enabled" on={s.enabled} disabled={readOnly} onToggle={() => edit({ enabled: !s.enabled })} />
      </FieldRow>
      <FieldRow label="Connection" hint={data.broker_url_view || 'No broker configured yet.'}>
        <span class={data.enabled ? 'chip' : 'chip off'}>
          {data.enabled ? 'enabled' : 'disabled'}
        </span>
      </FieldRow>
    </Card>
  )
}

function RowHint({ row }: { row: ShowClusterRow }) {
  if (!row.toCluster) return <>{row.hint}</>
  return (
    <>
      {row.hint} <a href="#/settings/cluster">Settings &rsaquo; Cluster</a>.
    </>
  )
}

function DeviceRows({ s, edit, readOnly }: FormProps) {
  const cluster = s.cluster_device
  const newRow = haDeviceRow(cluster, NEW_ENTITIES_HINT)
  const selectRow = haDeviceRow(cluster, SCENE_SELECT_HINT)
  return (
    <>
      <FieldRow label="Device for new entities" hint={<RowHint row={newRow} />}>
        <HaDeviceChoice
          value={s.new_entities_ha_device}
          cluster={cluster}
          locked={readOnly}
          onPick={(next) => edit({ new_entities_ha_device: next })}
        />
      </FieldRow>
      <FieldRow label="Scene select device" hint={<RowHint row={selectRow} />}>
        <HaDeviceChoice
          value={s.scene_select_ha_device}
          cluster={cluster}
          locked={readOnly}
          onPick={(next) => edit({ scene_select_ha_device: next })}
        />
      </FieldRow>
    </>
  )
}

function ClusterFaceCard({ s, edit, readOnly, own }: FormProps & { own: ClusterOwn | undefined }) {
  const row = showClusterRow(own)
  const line = ownPublisherLine(own)
  return (
    <Card title="Cluster">
      <FieldRow label="Publish the cluster’s channels and scenes" hint={<RowHint row={row} />}>
        <Switch label="Publish the cluster’s channels and scenes"
          on={s.show_cluster}
          disabled={readOnly || row.disabled}
          onToggle={() => edit({ show_cluster: !s.show_cluster })}
        />
      </FieldRow>
      {line && (
        <FieldRow label="Publisher">
          <VerdictChip v={line} />
        </FieldRow>
      )}
      <DeviceRows s={s} edit={edit} readOnly={readOnly} />
    </Card>
  )
}

async function readHa(): Promise<HaRead> {
  const [settings, adapters] = await Promise.all([api.homeAssistantSettings(), api.adapters()])
  const adapter = adapters.adapters.find((a) => a.adapter_id === ADAPTER)
  return { ...settings, scene_select_ha_device: adapter?.scene_select_ha_device }
}

async function sendHaPatch(patch: HaPatch) {
  const { settings, adapter } = haSplit(patch)
  if (Object.keys(settings).length > 0) await api.patchHomeAssistantSettings(settings)
  if (adapter.scene_select_ha_device !== undefined) await api.patchAdapter(ADAPTER, adapter)
}

function useHaEdits(data: HaRead | null, standby: boolean, busy: boolean, clusterOff: boolean) {
  const [edits, setEdits] = useState<HaEdits | null>(null)
  useEffect(() => {
    if (data) setEdits((now) => haOnRead(now, data, standby))
  }, [data, standby])
  useEffect(() => {
    if (clusterOff) setEdits(haWithoutCluster)
  }, [clusterOff])
  const edit: Edit = (change) => {
    if (data) setEdits((now) => haEdit(now, change, data, standby, busy))
  }
  const sendEdits = async () => {
    const sent = await sendFieldsOnFreshRead<HaShown>(edits ?? {}, readHa, (patch) => sendHaPatch(haWritable(patch)))
    setEdits((now) => now && withoutSent(now, sent))
  }
  return { edits, edit, sendEdits, discard: () => setEdits(null) }
}

async function republish(withBusy: (fn: () => Promise<void>) => Promise<void>) {
  await withBusy(async () => {
    try {
      const accepted = await api.publishHomeAssistantDiscovery()
      const end = opEnd(await trackOp('Discovery', accepted))
      if (end === 'failed') notify('Discovery', 'failed', 'The republish did not complete')
      if (end === 'not_known') notifyNotKnown('Discovery', 'the republish may not have completed')
    } catch (e) {
      notifyStartFailure('Discovery', e, false)
    }
  })
}

function HaHead({ children }: { children: ComponentChildren }) {
  return (
    <div class="head">
      <h1>Home Assistant</h1>
      <span class="sub">
        The controller publishes itself over MQTT and Home Assistant discovers it. Nothing
        is announced while this is off.
      </span>
      {children}
    </div>
  )
}

export function SettingsHomeAssistant() {
  const { data, error, busy, save, withBusy } = useSettingsDraft(readHa)
  const standby = controllerRole.value === 'standby'
  const { read } = useClusterStatus()
  const clusterOff = read?.status.own.state === 'off'
  const { edits, edit, sendEdits, discard } = useHaEdits(data, standby, busy, clusterOff)
  const peerUrl = usePeerUrl(standby)
  const patch = data ? haPatch(edits, data, standby) : {}
  const dirty = Object.keys(patch).length
  const [, leaveBar] = useLeaveGuard(dirty > 0 ? SETTINGS_DRAFT : null, discard)
  if (!data) return <Loaded what="the Home Assistant settings" data={data} error={error} />
  const s = haShown(edits, data, standby)
  const idBad = !TOPIC_SAFE.test(s.controller_id) || s.controller_id.length > MAX_CONTROLLER_ID
  const form: FormProps = { s, edit, readOnly: standby }

  return (
    <Loaded what="the Home Assistant settings" data={data} error={error}>
      <HaHead>
        {!standby && (
          <SettingsActions busy={busy} dirty={dirty} blocked={idBad} fields={haUnsavedLine(patch)} discard={discard} apply={() => void save('Home Assistant', sendEdits)} />
        )}
      </HaHead>
      {standby && <StandbyBanner peerUrl={peerUrl}>{STANDBY_TEXT}</StandbyBanner>}
      <Dim on={standby}>
        <Integration {...form} data={data} />
        <ClusterFaceCard {...form} own={read?.status.own} />
        <Broker {...form} />
        <Topics {...form} idBad={idBad} />
        <Publishing {...form} busy={busy} enabled={data.enabled} withBusy={withBusy} />
      </Dim>
      {leaveBar}
    </Loaded>
  )
}

function Broker({ s, edit, readOnly }: FormProps) {
  return (
    <Card title="Broker">
      <FieldRow label="Host">
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="Broker host"
          value={s.broker_host}
          onCommit={(raw) => edit({ broker_host: raw.slice(0, MAX_HOST) })}
        />
      </FieldRow>
      <FieldRow label="Port">
        <NumberText
          label="Broker port"
          disabled={readOnly}
          value={s.broker_port}
          read={(raw) => typedNumber(raw, PORTS)}
          change={(broker_port) => edit({ broker_port })}
        />
      </FieldRow>
      <FieldRow label="Username">
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="Broker username"
          value={s.broker_username}
          onCommit={(raw) => edit({ broker_username: raw.slice(0, MAX_USERNAME) })}
        />
      </FieldRow>
      <FieldRow
        label="Password"
        hint={
          s.broker_password_set
            ? 'A password is stored. Leave blank to keep it.'
            : 'No password stored.'
        }
      >
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="Broker password"
          value={s.broker_password ?? ''}
          onCommit={(raw) => edit({ broker_password: raw.slice(0, MAX_PASSWORD) })}
        />
      </FieldRow>
    </Card>
  )
}

function Topics({ s, edit, readOnly, idBad }: FormProps & { idBad: boolean }) {
  return (
    <Card title="Topics and identity">
      <FieldRow label="Discovery prefix">
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="Discovery prefix"
          value={s.discovery_prefix}
          onCommit={(raw) => edit({ discovery_prefix: raw.slice(0, MAX_PREFIX) })}
        />
      </FieldRow>
      <FieldRow label="State prefix">
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="State prefix"
          value={s.state_topic_prefix}
          onCommit={(raw) => edit({ state_topic_prefix: raw.slice(0, MAX_PREFIX) })}
        />
      </FieldRow>
      <FieldRow
        label="Controller ID"
        hint="Roots every entity's identity. Changing it after publishing orphans every entity in Home Assistant. Letters, digits, - and _ only."
      >
        <EditableText
          disabled={readOnly}
          cls="txt code"
          label="Controller ID"
          bad={idBad}
          value={s.controller_id}
          onCommit={(raw) => edit({ controller_id: raw.slice(0, MAX_CONTROLLER_ID) })}
        />
      </FieldRow>
    </Card>
  )
}

const QOS: readonly Choice<number>[] = [
  [0, '0'],
  [1, '1'],
]

function Publishing({
  s,
  edit,
  readOnly,
  busy,
  enabled,
  withBusy,
}: FormProps & {
  busy: boolean
  enabled: boolean
  withBusy: (fn: () => Promise<void>) => Promise<void>
}) {
  return (
    <Card title="Publishing">
      <FieldRow label="QoS" hint="0 or 1; exactly-once has no place on a bridge that republishes state on every commit.">
        <Chips label="QoS" choices={QOS} on={s.publish_qos} disabled={readOnly} pick={(publish_qos) => edit({ publish_qos })} />
      </FieldRow>
      <FieldRow label="Retain state">
        <Switch label="Retain state" on={s.retain_state} disabled={readOnly} onToggle={() => edit({ retain_state: !s.retain_state })} />
      </FieldRow>
      <FieldRow label="Retain discovery">
        <Switch label="Retain discovery"
          on={s.retain_discovery}
          disabled={readOnly}
          onToggle={() => edit({ retain_discovery: !s.retain_discovery })}
        />
      </FieldRow>
      <FieldRow
        label="Expose input devices"
        hint="Panels and sensors as HA entities; each device also has its own switch."
      >
        <Switch label="Expose input devices"
          on={s.expose_input_devices}
          disabled={readOnly}
          onToggle={() => edit({ expose_input_devices: !s.expose_input_devices })}
        />
      </FieldRow>
      <FieldRow
        label="Discovery"
        hint="Runs as an operation; the controller paces the announcement."
      >
        <button class="btn" disabled={readOnly || busy || !enabled} onClick={() => void republish(withBusy)}>
          Republish all entities
        </button>
      </FieldRow>
    </Card>
  )
}
