import type {
  ClusterFace,
  ClusterOwn,
  ClusterOwnState,
  HaDevice,
  HomeAssistantSettings,
  HomeAssistantSettingsPatch,
} from '../api/types.js'
import type { Verdict } from './cluster-view.js'
import { fieldPatch, fieldsOnScreen, unsavedLineOf, withFieldEdit } from './field-edits.js'
import { NO_CLUSTER_DEVICE } from './ha-device-view.js'

export type HaRead = HomeAssistantSettings & { scene_select_ha_device?: HaDevice }

export type HaShown = HaRead & { broker_password?: string }

export type HaEdits = Partial<HaShown>

export type HaPatch = HomeAssistantSettingsPatch & { scene_select_ha_device?: HaDevice }

export interface HaSplit {
  settings: HomeAssistantSettingsPatch
  adapter: { scene_select_ha_device?: HaDevice }
}

const DEVICE_FIELDS: (keyof HaShown)[] = ['new_entities_ha_device', 'scene_select_ha_device']

const FIELD_LABELS: [keyof HaShown, string][] = [
  ['enabled', 'Enabled'],
  ['show_cluster', 'Publish the cluster’s channels and scenes'],
  ['new_entities_ha_device', 'Device for new entities'],
  ['scene_select_ha_device', 'Scene select device'],
  ['broker_host', 'Host'],
  ['broker_port', 'Port'],
  ['broker_username', 'Username'],
  ['broker_password', 'Password'],
  ['discovery_prefix', 'Discovery prefix'],
  ['state_topic_prefix', 'State prefix'],
  ['controller_id', 'Controller ID'],
  ['publish_qos', 'QoS'],
  ['retain_state', 'Retain state'],
  ['retain_discovery', 'Retain discovery'],
  ['expose_input_devices', 'Expose input devices'],
]

export function haEdit(
  edits: HaEdits | null,
  change: HaEdits,
  data: HaRead,
  standby: boolean,
  busy: boolean,
): HaEdits | null {
  if (busy || standby) return edits
  const next = withFieldEdit<HaShown>(edits ?? {}, change, data)
  if (next?.broker_password !== '') return next
  const { broker_password: _, ...rest } = next
  return Object.keys(rest).length > 0 ? rest : null
}

function without(edits: HaEdits | null, fields: readonly (keyof HaShown)[]): HaEdits | null {
  if (!edits || !fields.some((f) => f in edits)) return edits
  const rest: HaEdits = { ...edits }
  for (const f of fields) delete rest[f]
  return Object.keys(rest).length > 0 ? rest : null
}

export function haOnRead(edits: HaEdits | null, data: HaRead, standby: boolean): HaEdits | null {
  if (standby || !edits) return null
  const draft = data.cluster_device === null ? without(edits, DEVICE_FIELDS) : edits
  if (!draft) return null
  const kept = withFieldEdit<HaShown>(draft, {}, data)
  return Object.keys(kept ?? {}).length < Object.keys(draft).length ? kept : draft
}

export function haWithoutCluster(edits: HaEdits | null): HaEdits | null {
  return without(edits, ['show_cluster'])
}

export function haWritable(patch: HaEdits): HaPatch {
  const { broker_password_set: _set, broker_url_view: _view, cluster_device: _device, ...writable } = patch
  return writable
}

export function haSplit(patch: HaPatch): HaSplit {
  const { scene_select_ha_device, ...settings } = patch
  return { settings, adapter: scene_select_ha_device === undefined ? {} : { scene_select_ha_device } }
}

export function haShown(edits: HaEdits | null, data: HaRead, standby: boolean): HaShown {
  return standby ? data : fieldsOnScreen<HaShown>(edits ?? {}, data)
}

export function haPatch(edits: HaEdits | null, data: HaRead, standby: boolean): HaPatch {
  if (standby || !edits) return {}
  return haWritable(fieldPatch<HaShown>(edits, data))
}

export function haUnsavedLine(patch: HaPatch): string {
  return unsavedLineOf<HaShown>(FIELD_LABELS, patch)
}

export const NEW_ENTITIES_HINT =
  'Where Home Assistant shows a lamp, group or input device when it is created. Changing it moves nothing that exists; each one has its own choice on its screen.'

export const SCENE_SELECT_HINT = 'Where Home Assistant shows the adapter’s scene select.'

export const NO_CLUSTER_DEVICE_REASON = `${NO_CLUSTER_DEVICE} Turn it on and name it under`

export function haDeviceRow(cluster: string | null, hint: string): ShowClusterRow {
  if (cluster === null) return { disabled: true, hint: NO_CLUSTER_DEVICE_REASON, toCluster: true }
  return { disabled: false, hint, toCluster: false }
}

export const FACE_HINT =
  'The live node with the lowest number that has this on publishes them as one device named “DALI cluster” and the cluster’s name. Every node keeps publishing its own lamps, groups, scenes and inputs.'

export const CLUSTER_OFF_REASON = 'The cluster is off on this node. Turn it on first under'

const READING_REASON = 'Reading the cluster…'

export interface ShowClusterRow {
  disabled: boolean
  hint: string
  toCluster: boolean
}

export function showClusterRow(own: ClusterOwn | null | undefined): ShowClusterRow {
  if (!own) return { disabled: true, hint: READING_REASON, toCluster: false }
  if (own.state === 'off') return { disabled: true, hint: CLUSTER_OFF_REASON, toCluster: true }
  return { disabled: false, hint: FACE_HINT, toCluster: false }
}

export function publisherLine(face: ClusterFace): Verdict {
  switch (face.state) {
    case 'off':
      return { tone: 'plain', text: 'Nobody' }
    case 'pending':
      return { tone: 'plain', text: 'Waiting to hear the cluster' }
    case 'publishing':
      return { tone: 'ok', text: 'This controller' }
    case 'another_node_publishes':
      return { tone: 'plain', text: face.node === null ? 'Another node' : `Node ${face.node}` }
  }
}

const HEARS_NO_CLUSTER: readonly ClusterOwnState[] = ['off', 'no_address', 'bind_failed', 'waiting']

export function ownPublisherLine(own: ClusterOwn | null | undefined): Verdict | null {
  if (!own || HEARS_NO_CLUSTER.includes(own.state)) return null
  return publisherLine(own.home_assistant_face)
}
