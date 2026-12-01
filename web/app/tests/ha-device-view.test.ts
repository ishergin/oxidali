import assert from 'node:assert/strict'
import test from 'node:test'

import {
  NO_CLUSTER_DEVICE,
  READING_CLUSTER_DEVICE,
  haDeviceChoices,
  haDeviceReason,
  haDeviceShown,
} from '../src/screens/ha-device-view.js'

test('the cluster choice names the cluster device when the node has one', () => {
  assert.deepEqual(haDeviceChoices('hall'), [
    { value: 'controller', label: 'Controller' },
    { value: 'cluster', label: 'Cluster “hall”' },
  ])
  assert.equal(haDeviceChoices(null)[1]?.label, 'Cluster')
  assert.equal(haDeviceChoices(undefined)[1]?.label, 'Cluster')
})

test('the choice is locked, with its reason, until a cluster device is known', () => {
  assert.equal(haDeviceReason('hall'), null)
  assert.equal(haDeviceReason(null), NO_CLUSTER_DEVICE)
  assert.equal(haDeviceReason(undefined), READING_CLUSTER_DEVICE)
})

test('the choice is shown while a cluster device exists or an entity still sits on the cluster', () => {
  assert.equal(haDeviceShown('hall', ['controller']), true)
  assert.equal(haDeviceShown('hall', []), true)
  assert.equal(haDeviceShown(null, ['controller', undefined]), false)
  assert.equal(haDeviceShown(undefined, ['controller']), false)
  assert.equal(haDeviceShown(null, ['controller', 'cluster']), true)
  assert.equal(haDeviceShown(undefined, ['cluster']), true)
})
