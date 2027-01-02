import assert from 'node:assert/strict'
import test from 'node:test'

import { type Hold, routeHolds, staysNowhere, staysOn } from '../src/route-hold.js'
import { routeOf } from '../src/routes.js'

const hold = (stays: Hold['stays'] = staysNowhere): Hold => ({ ask: () => undefined, stays, drop: () => undefined })

test('a draft asks before any page but the ones it lives on', () => {
  const holds = routeHolds()
  const device = hold(staysOn('device', { short: '7' }))
  holds.add(device)
  assert.equal(holds.whoAsks(routeOf('#/devices/7/levels')), null)
  assert.equal(holds.whoAsks(routeOf('#/devices/7')), null)
  assert.equal(holds.whoAsks(routeOf('#/devices/8/levels')), device)
  assert.equal(holds.whoAsks(routeOf('#/devices')), device)
})

test('the cluster draft lives on every tab of the cluster, a scene draft on its own scene only', () => {
  const holds = routeHolds()
  const cluster = hold(staysOn('cluster'))
  const release = holds.add(cluster)
  for (const tab of ['#/cluster', '#/cluster/scenes', '#/cluster/channels/3', '#/cluster/lamps']) assert.equal(holds.whoAsks(routeOf(tab)), null, tab)
  assert.equal(holds.whoAsks(routeOf('#/rooms')), cluster)
  release()
  const scene = hold()
  holds.add(scene)
  assert.equal(holds.whoAsks(routeOf('#/scenes/4')), scene)
})

test('two drafts on one page ask one after the other', () => {
  const holds = routeHolds()
  const first = hold()
  const second = hold()
  const releaseFirst = holds.add(first)
  const releaseSecond = holds.add(second)
  assert.equal(holds.whoAsks(routeOf('#/')), first)
  releaseFirst()
  assert.equal(holds.isHeld(), true)
  assert.equal(holds.whoAsks(routeOf('#/')), second)
  releaseSecond()
  assert.equal(holds.isHeld(), false)
  assert.equal(holds.whoAsks(routeOf('#/')), null)
})

test('a page that leaves by itself after its own save asks nobody', () => {
  const holds = routeHolds()
  const release = holds.add(hold())
  holds.clear()
  assert.equal(holds.whoAsks(routeOf('#/rooms')), null)
  release()
  assert.equal(holds.isHeld(), false)
})
