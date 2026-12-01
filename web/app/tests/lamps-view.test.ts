import assert from 'node:assert/strict'
import test from 'node:test'

import type { VirtualLamp } from '../src/api/types.js'
import { BASE_COLUMNS, CLUSTER_COLUMNS, clusterLampPatch, clusterNodeOf, lampColumns } from '../src/screens/lamps-view.js'
import { own } from './cluster-fixtures.js'

test('the Cluster and Cluster lamp columns follow the cluster switch', () => {
  assert.equal(clusterNodeOf(own({ state: 'off', node_number: 2 })), null)
  assert.equal(clusterNodeOf(own({ state: 'running', node_number: 2 })), 2)
  assert.equal(clusterNodeOf(own({ state: 'listening', node_number: 0 })), 0)
  assert.equal(clusterNodeOf(null), null)
  assert.equal(clusterNodeOf(undefined), null)
  assert.equal(lampColumns(null), BASE_COLUMNS)
  assert.equal(lampColumns(2), BASE_COLUMNS + CLUSTER_COLUMNS)
  assert.equal(lampColumns(0), BASE_COLUMNS + CLUSTER_COLUMNS)
})

test('the Cluster lamp toggle patches only the flag, to its opposite', () => {
  const lamp = { virtual_lamp_id: 3, cluster_lamp: false } as VirtualLamp
  assert.deepEqual(clusterLampPatch(lamp), { cluster_lamp: true })
  assert.deepEqual(clusterLampPatch({ ...lamp, cluster_lamp: true }), { cluster_lamp: false })
})
