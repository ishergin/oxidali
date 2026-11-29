import assert from 'node:assert/strict'
import test from 'node:test'

import type { ClusterFaceState, HomeAssistantSettings } from '../src/api/types.js'
import {
  CLUSTER_OFF_REASON,
  FACE_HINT,
  clusterPageFaceLine,
  faceLine,
  haEdit,
  haOnRead,
  haPatch,
  haShown,
  haUnsavedLine,
  haWithoutCluster,
  haWritable,
  ownFaceLine,
  showClusterRow,
} from '../src/screens/home-assistant-view.js'
import { own } from './cluster-fixtures.js'

const stored: HomeAssistantSettings = {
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
}

const face = (state: ClusterFaceState, node: number | null = null) => ({ state, node })

test('each face state reads as the line the screen shows', () => {
  assert.equal(faceLine(face('off')), null)
  assert.deepEqual(faceLine(face('pending')), { tone: 'plain', text: 'Waiting to hear the cluster' })
  assert.deepEqual(faceLine(face('publishing', 1)), { tone: 'ok', text: 'This controller shows the cluster' })
  assert.deepEqual(faceLine(face('another_node_publishes', 0)), { tone: 'plain', text: 'Node 0 shows the cluster' })
  assert.deepEqual(faceLine(face('conflict', 2)), {
    tone: 'warn',
    text: 'Node 2 already shows the cluster; this one is withdrawn',
  })
  assert.deepEqual(faceLine(face('face_silent', 3)), {
    tone: 'warn',
    text: 'The face (node 3) is silent; own discovery stays withdrawn',
  })
})

test('a state that names a node still reads when the node is not given', () => {
  assert.equal(faceLine(face('another_node_publishes'))?.text, 'Another node shows the cluster')
  assert.equal(faceLine(face('conflict'))?.text, 'Another node already shows the cluster; this one is withdrawn')
  assert.equal(faceLine(face('face_silent'))?.text, 'The face is silent; own discovery stays withdrawn')
})

test('the face line follows each new cluster status, and is absent while the cluster is off', () => {
  assert.equal(ownFaceLine(undefined), null)
  assert.equal(ownFaceLine(own({ state: 'off', home_assistant_face: face('pending') })), null)
  assert.equal(ownFaceLine(own({ home_assistant_face: face('pending') }))?.text, 'Waiting to hear the cluster')
  assert.equal(
    ownFaceLine(own({ home_assistant_face: face('publishing', 1) }))?.text,
    'This controller shows the cluster',
  )
  assert.equal(ownFaceLine(own({ home_assistant_face: face('off') })), null)
})

test('the switch is offered only on a node whose cluster is on, and says why otherwise', () => {
  assert.deepEqual(showClusterRow(own()), { disabled: false, hint: FACE_HINT, toCluster: false })
  assert.deepEqual(showClusterRow(own({ state: 'no_address' })), { disabled: false, hint: FACE_HINT, toCluster: false })
  assert.deepEqual(showClusterRow(own({ state: 'off' })), { disabled: true, hint: CLUSTER_OFF_REASON, toCluster: true })
  assert.equal(showClusterRow(undefined).disabled, true)
  assert.match(FACE_HINT, /lowest number/)
})

test('turning the switch on is one unsaved change and reaches the patch', () => {
  const edits = haEdit(null, { show_cluster: true }, stored, false, false)
  assert.deepEqual(haPatch(edits, stored, false), { show_cluster: true })
  assert.equal(haUnsavedLine(haPatch(edits, stored, false)), '1 unsaved change · Show the cluster')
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
  assert.equal(haUnsavedLine(haPatch(two, stored, false)), '2 unsaved changes · Show the cluster, Port')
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

test('Settings → Cluster names the face, or that no node shows the cluster, while the cluster is on', () => {
  assert.equal(clusterPageFaceLine(own({ state: 'off' })), null)
  assert.equal(clusterPageFaceLine(undefined), null)
  assert.deepEqual(clusterPageFaceLine(own()), { tone: 'plain', text: 'No node shows the cluster' })
  assert.equal(
    clusterPageFaceLine(own({ home_assistant_face: face('another_node_publishes', 0) }))?.text,
    'Node 0 shows the cluster',
  )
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
    ...Object.fromEntries(Object.entries(stored).filter(([k]) => k !== 'broker_password_set' && k !== 'broker_url_view')),
    broker_password: 'x',
  })
})
