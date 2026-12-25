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

test('the firmware of the buttons has a page of its own', () => {
  assert.equal(routeOf('#/button-firmware').name, 'button-firmware')
  assert.equal(routeOf('#/firmware').name, 'firmware')
})
