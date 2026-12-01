import assert from 'node:assert/strict'
import test from 'node:test'

import type { VirtualLamp } from '../src/api/types.js'
import { BASE_COLUMNS, CLUSTER_COLUMNS, HA_DEVICE_COLUMNS, clusterLampPatch, clusterNodeOf, lampColumns } from '../src/screens/lamps-view.js'
import { own } from './cluster-fixtures.js'

test('the Cluster and Cluster lamp columns follow the cluster switch', () => {
  assert.equal(clusterNodeOf(own({ state: 'off', node_number: 2 })), null)
  assert.equal(clusterNodeOf(own({ state: 'running', node_number: 2 })), 2)
  assert.equal(clusterNodeOf(own({ state: 'listening', node_number: 0 })), 0)
  assert.equal(clusterNodeOf(null), null)
  assert.equal(clusterNodeOf(undefined), null)
  assert.equal(lampColumns(null, false), BASE_COLUMNS)
  assert.equal(lampColumns(2, false), BASE_COLUMNS + CLUSTER_COLUMNS)
  assert.equal(lampColumns(0, false), BASE_COLUMNS + CLUSTER_COLUMNS)
})

test('the HA device column adds to the count on its own and beside the cluster columns', () => {
  assert.equal(lampColumns(null, true), BASE_COLUMNS + HA_DEVICE_COLUMNS)
  assert.equal(lampColumns(1, true), BASE_COLUMNS + CLUSTER_COLUMNS + HA_DEVICE_COLUMNS)
})

test('the Cluster lamp toggle patches only the flag, to its opposite', () => {
  const lamp = { virtual_lamp_id: 3, cluster_lamp: false } as VirtualLamp
  assert.deepEqual(clusterLampPatch(lamp), { cluster_lamp: true })
  assert.deepEqual(clusterLampPatch({ ...lamp, cluster_lamp: true }), { cluster_lamp: false })
})
