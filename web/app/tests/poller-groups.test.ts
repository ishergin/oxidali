import assert from 'node:assert/strict'
import test from 'node:test'

import { POLLER_GROUPS, POLLER_GROUP_LABEL, withGroupToggled } from '../src/screens/poller-groups.js'

const shown = ['runtime_status', 'common_102', 'groups', 'extended']

test('switching a group off removes only that group', () => {
  assert.deepEqual(withGroupToggled(['runtime_status', 'groups'], 'runtime_status', shown), ['groups'])
})

test('switching a group on places it in the order the screen shows', () => {
  assert.deepEqual(withGroupToggled(['groups'], 'common_102', shown), ['common_102', 'groups'])
})

test('a group the screen has no chip for survives toggling the others', () => {
  const stored = ['runtime_status', 'dt7_switching']
  const on = withGroupToggled(stored, 'extended', shown)
  assert.deepEqual(on, ['runtime_status', 'extended', 'dt7_switching'])
  assert.deepEqual(withGroupToggled(on, 'extended', shown), stored)
  assert.deepEqual(withGroupToggled(stored, 'runtime_status', shown), ['dt7_switching'])
})

test('a stored DT7 group is visible and removable in the same order as a poller read', () => {
  assert.equal(POLLER_GROUP_LABEL.dt7_switching, 'DT7 switching')
  assert.deepEqual(POLLER_GROUPS, [
    'runtime_status', 'common_102', 'dt8_color', 'dt6_led', 'groups', 'scenes', 'extended', 'dt7_switching',
  ])
  assert.deepEqual(withGroupToggled(['extended'], 'dt7_switching', POLLER_GROUPS), ['extended', 'dt7_switching'])
  assert.deepEqual(withGroupToggled(['dt7_switching'], 'dt7_switching', POLLER_GROUPS), [])
})
