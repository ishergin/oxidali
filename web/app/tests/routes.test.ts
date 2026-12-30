import assert from 'node:assert/strict'
import test from 'node:test'

import { routeOf } from '../src/routes.js'

test('every tab of an input device opens that device', () => {
  assert.deepEqual(routeOf('#/input-devices/5'), { name: 'input-device', params: { short: '5' } })
  for (const tab of ['keys', 'settings', 'statistics', '0']) {
    assert.deepEqual(routeOf(`#/input-devices/5/${tab}`), { name: 'input-device', params: { short: '5', instance: tab } })
  }
  assert.equal(routeOf('#/input-devices/5/other').name, 'dashboard')
})

test('the firmware of the controller and of the buttons is one page', () => {
  assert.deepEqual(routeOf('#/firmware'), { name: 'firmware', params: {} })
})

test('the table of rooms and the page of one room are two screens', () => {
  assert.deepEqual(routeOf('#/rooms'), { name: 'rooms', params: {} })
  assert.deepEqual(routeOf('#/rooms/12'), { name: 'room', params: { id: '12' } })
  assert.equal(routeOf('#/rooms/hall').name, 'dashboard')
})
