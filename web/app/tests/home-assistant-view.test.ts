import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterFaceState } from '../src/api/types.js'
import {
  CLUSTER_OFF_REASON,
  FACE_HINT,
  type HaRead,
  NEW_ENTITIES_HINT,
  NO_CLUSTER_DEVICE_REASON,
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
  publisherLine,
  showClusterRow,
} from '../src/screens/home-assistant-view.js'
import { own } from './cluster-fixtures.js'

const stored: HaRead = {
  enabled: true,
  broker_host: 'mqtt.example.org',
  broker_port: 1883,
  broker_username: 'ha-user',
  broker_password_set: true,
  broker_url_view: 'mqtt://mqtt.example.org:1883',
  discovery_prefix: 'homeassistant',
  state_topic_prefix: 'dali',
  controller_id: 'dali-9b07e4',
  publish_qos: 1,
  retain_state: true,
  retain_discovery: true,
  expose_input_devices: true,
  show_cluster: false,
  new_entities_ha_device: 'controller',
  cluster_device: 'hall',
  scene_select_ha_device: 'controller',
}

const face = (state: ClusterFaceState, node: number | null = null) => ({ state, node })

test('each standing reads as the publisher the screen shows', () => {
  assert.deepEqual(publisherLine(face('off')), { tone: 'plain', text: 'Nobody' })
  assert.deepEqual(publisherLine(face('pending')), { tone: 'plain', text: 'Waiting to hear the cluster' })
  assert.deepEqual(publisherLine(face('publishing', 1)), { tone: 'ok', text: 'This controller' })
  assert.deepEqual(publisherLine(face('another_node_publishes', 0)), { tone: 'plain', text: 'Node 0' })
  assert.equal(publisherLine(face('another_node_publishes'))?.text, 'Another node')
})

test('the publisher line follows each new cluster status, and is absent while this node hears no cluster', () => {
  assert.equal(ownPublisherLine(undefined), null)
  assert.equal(ownPublisherLine(own({ state: 'off', home_assistant_face: face('pending') })), null)
  for (const state of ['no_address', 'bind_failed', 'waiting'] as const) assert.equal(ownPublisherLine(own({ state, home_assistant_face: face('off') })), null, state)
  assert.equal(ownPublisherLine(own({ state: 'listening', home_assistant_face: face('pending') }))?.text, 'Waiting to hear the cluster')
  assert.equal(ownPublisherLine(own({ home_assistant_face: face('pending') }))?.text, 'Waiting to hear the cluster')
  assert.equal(ownPublisherLine(own({ home_assistant_face: face('publishing', 1) }))?.text, 'This controller')
  assert.equal(ownPublisherLine(own({ home_assistant_face: face('off') }))?.text, 'Nobody')
})

test('the switch is offered only on a node whose cluster is on, and says why otherwise', () => {
  assert.deepEqual(showClusterRow(own()), { disabled: false, hint: FACE_HINT, toCluster: false })
  assert.deepEqual(showClusterRow(own({ state: 'no_address' })), { disabled: false, hint: FACE_HINT, toCluster: false })
  assert.deepEqual(showClusterRow(own({ state: 'off' })), { disabled: true, hint: CLUSTER_OFF_REASON, toCluster: true })
  assert.equal(showClusterRow(undefined).disabled, true)
  assert.match(FACE_HINT, /lowest number/)
  assert.match(FACE_HINT, /Every node keeps publishing its own/)
  assert.doesNotMatch(FACE_HINT, /every node’s lamps/)
})

test('turning the switch on is one unsaved change and reaches the patch', () => {
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  assert.deepEqual(haPatch(edits, stored, false), { show_cluster: true })
  assert.equal(haUnsavedLine(haPatch(edits, stored, false)), '1 unsaved change · Publish the cluster’s channels and scenes')
  assert.equal(haShown(edits, stored, false).show_cluster, true)
  assert.equal(haEdit(edits, { show_cluster: false }, stored, false, false), null)
})

test('a draft beats the poll for its own field, and the poll moves every other field', () => {
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  const polled = { ...stored, retain_state: false, broker_url_view: 'mqtt://other:1883' }
  const kept = haOnRead(edits, polled, false)
  assert.deepEqual(kept, { show_cluster: true })
  assert.equal(haShown(kept, polled, false).show_cluster, true)
  assert.equal(haShown(kept, polled, false).retain_state, false)
  assert.deepEqual(haPatch(kept, polled, false), { show_cluster: true })
})

test('a draft the controller has caught up with is dropped', () => {
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  assert.equal(haOnRead(edits, { ...stored, show_cluster: true }, false), null)
})

test('the unsaved line counts every field the draft holds', () => {
  const one = haEdit(null, { show_cluster: true }, stored, false, false)
  const two = haEdit(one, { broker_port: 8883 }, stored, false, false)
  assert.equal(haUnsavedLine(haPatch(two, stored, false)), '2 unsaved changes · Publish the cluster’s channels and scenes, Port')
  assert.equal(haUnsavedLine({}), 'No unsaved changes')
})

test('a typed password is sent, a cleared one is no edit', () => {
  const typed = haEdit(null, { broker_password: 'secret' }, stored, false, false)
  assert.deepEqual(haPatch(typed, stored, false), { broker_password: 'secret' })
  assert.equal(haEdit(typed, { broker_password: '' }, stored, false, false), null)
})

test('a standby takes no edit, keeps no draft and shows what the active board sent', () => {
  assert.equal(haEdit(null, { show_cluster: true }, stored, true, false), null)
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  assert.equal(haOnRead(edits, stored, true), null)
  assert.deepEqual(haPatch(edits, stored, true), {})
  assert.equal(haShown(edits, stored, true).show_cluster, false)
})

test('an edit while Apply is in flight is not taken', () => {
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  assert.equal(haEdit(edits, { retain_state: false }, stored, false, true), edits)
})

test('a poll that changes nothing in the draft keeps the same draft', () => {
  const edits = haEdit(null, { show_cluster: true, broker_port: 8883 }, stored, false, false)
  assert.equal(haOnRead(edits, { ...stored, retain_state: false }, false), edits)
})

test('the cluster turning off takes the switch out of the draft and keeps every other edit', () => {
  const edits = haEdit(null, { show_cluster: true, broker_port: 8883 }, stored, false, false)
  assert.deepEqual(haWithoutCluster(edits), { broker_port: 8883 })
  assert.equal(haWithoutCluster(haEdit(null, { show_cluster: true }, stored, false, false)), null)
  const portOnly = haEdit(null, { broker_port: 8883 }, stored, false, false)
  assert.equal(haWithoutCluster(portOnly), portOnly)
})

test('what is sent never carries the read-only fields', () => {
  assert.deepEqual(haWritable({ ...stored, broker_password: 'x' }), {
    ...Object.fromEntries(
      Object.entries(stored).filter(([k]) => !['broker_password_set', 'broker_url_view', 'cluster_device'].includes(k)),
    ),
    broker_password: 'x',
  })
})

test('the device rows are offered only while the node names a cluster device, and say why otherwise', () => {
  assert.deepEqual(haDeviceRow('hall', NEW_ENTITIES_HINT), { disabled: false, hint: NEW_ENTITIES_HINT, toCluster: false })
  assert.deepEqual(haDeviceRow(null, NEW_ENTITIES_HINT), { disabled: true, hint: NO_CLUSTER_DEVICE_REASON, toCluster: true })
  assert.match(NEW_ENTITIES_HINT, /moves nothing that exists/)
})

test('the scene select device goes to the adapter, every other field to the settings', () => {
  const edits = haEdit(null, { scene_select_ha_device: 'cluster', new_entities_ha_device: 'cluster' }, stored, false, false)
  const patch = haPatch(edits, stored, false)
  assert.deepEqual(haSplit(patch), {
    settings: { new_entities_ha_device: 'cluster' },
    adapter: { scene_select_ha_device: 'cluster' },
  })
  assert.equal(haUnsavedLine(patch), '2 unsaved changes · Device for new entities, Scene select device')
  assert.deepEqual(haSplit({ show_cluster: true }), { settings: { show_cluster: true }, adapter: {} })
})

test('a read without a cluster device takes the device choices out of the draft and keeps every other edit', () => {
  const edits = haEdit(null, { scene_select_ha_device: 'cluster', broker_port: 8883 }, stored, false, false)
  assert.deepEqual(haOnRead(edits, { ...stored, cluster_device: null }, false), { broker_port: 8883 })
  const deviceOnly = haEdit(null, { new_entities_ha_device: 'cluster' }, stored, false, false)
  assert.equal(haOnRead(deviceOnly, { ...stored, cluster_device: null }, false), null)
  assert.equal(haOnRead(edits, stored, false), edits)
})

test('what is sent never carries the cluster device name', () => {
  assert.equal('cluster_device' in haPatch(haEdit(null, { cluster_device: 'other' }, stored, false, false), stored, false), false)
})
