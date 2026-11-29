import type { ClusterFace, ClusterOwn, HomeAssistantSettings, HomeAssistantSettingsPatch } from '../api/types.js'
import type { Verdict } from './cluster-view.js'
import { fieldPatch, fieldsOnScreen, unsavedLineOf, withFieldEdit } from './field-edits.js'

export type HaShown = HomeAssistantSettings & { broker_password?: string }

export type HaEdits = Partial<HaShown>

const FIELD_LABELS: [keyof HaShown, string][] = [
  ['enabled', 'Enabled'],
  ['show_cluster', 'Show the cluster'],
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
  data: HomeAssistantSettings,
  standby: boolean,
  busy: boolean,
): HaEdits | null {
  if (busy || standby) return edits
  const next = withFieldEdit<HaShown>(edits ?? {}, change, data)
  if (next?.broker_password !== '') return next
  const { broker_password: _, ...rest } = next
  return Object.keys(rest).length > 0 ? rest : null
}

export function haOnRead(edits: HaEdits | null, data: HomeAssistantSettings, standby: boolean): HaEdits | null {
  if (standby || !edits) return null
  const kept = withFieldEdit<HaShown>(edits, {}, data)
  return Object.keys(kept ?? {}).length < Object.keys(edits).length ? kept : edits
}

export function haWithoutCluster(edits: HaEdits | null): HaEdits | null {
  if (!edits || !('show_cluster' in edits)) return edits
  const { show_cluster: _, ...rest } = edits
  return Object.keys(rest).length > 0 ? rest : null
}

export function haWritable(patch: HaEdits): HomeAssistantSettingsPatch {
  const { broker_password_set: _set, broker_url_view: _view, ...writable } = patch
  return writable
}

export function haShown(edits: HaEdits | null, data: HomeAssistantSettings, standby: boolean): HaShown {
  return standby ? data : fieldsOnScreen<HaShown>(edits ?? {}, data)
}

export function haPatch(
  edits: HaEdits | null,
  data: HomeAssistantSettings,
  standby: boolean,
): HomeAssistantSettingsPatch {
  if (standby || !edits) return {}
  return haWritable(fieldPatch<HaShown>(edits, data))
}

export function haUnsavedLine(patch: HomeAssistantSettingsPatch): string {
  return unsavedLineOf<HaShown>(FIELD_LABELS, patch)
}

export const FACE_HINT =
  'The face is the live node with the lowest number that has this on. It shows every node’s lamps, the cluster’s channels and its scenes in Home Assistant as one device.'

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

const nodeName = (node: number | null, unknown: string) => (node === null ? unknown : `Node ${node}`)

export function faceLine(face: ClusterFace): Verdict | null {
  switch (face.state) {
    case 'off':
      return null
    case 'pending':
      return { tone: 'plain', text: 'Waiting to hear the cluster' }
    case 'publishing':
      return { tone: 'ok', text: 'This controller shows the cluster' }
    case 'another_node_publishes':
      return { tone: 'plain', text: `${nodeName(face.node, 'Another node')} shows the cluster` }
    case 'conflict':
      return {
        tone: 'warn',
        text: `${nodeName(face.node, 'Another node')} already shows the cluster; this one is withdrawn`,
      }
    case 'face_silent':
      return {
        tone: 'warn',
        text: `The face${face.node === null ? '' : ` (node ${face.node})`} is silent; own discovery stays withdrawn`,
      }
  }
}

export function ownFaceLine(own: ClusterOwn | null | undefined): Verdict | null {
  if (!own || own.state === 'off') return null
  return faceLine(own.home_assistant_face)
}

const NO_FACE: Verdict = { tone: 'plain', text: 'No node shows the cluster' }

export function clusterPageFaceLine(own: ClusterOwn | null | undefined): Verdict | null {
  if (!own || own.state === 'off') return null
  return faceLine(own.home_assistant_face) ?? NO_FACE
}
