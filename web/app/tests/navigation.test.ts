import assert from 'node:assert/strict'
import test from 'node:test'

import { navigation } from '../src/navigation.js'
import { type Hold, staysNowhere } from '../src/route-hold.js'

function browser(hash: string) {
  const shown: string[] = []
  const asked: (() => void)[] = []
  const told: string[] = []
  const pages = navigation({
    hash: () => hash,
    go: (next) => {
      if (next === hash) return
      hash = next
      pages.arrived()
    },
    putBack: (back) => {
      hash = back
    },
    show: ({ name }) => shown.push(name),
  })
  const draft = (name: string): Hold => ({ ask: (go) => asked.push(go), stays: staysNowhere, drop: () => told.push(name) })
  return { pages, shown, asked, told, draft, address: () => hash }
}

test('a page with a draft asks before the person goes, and the address stays', () => {
  const { pages, shown, asked, told, draft, address } = browser('#/devices/5')
  pages.hold(draft('device'))
  pages.nav('/rooms')
  assert.deepEqual([asked.length, address(), shown], [1, '#/devices/5', []])
  asked[0]()
  assert.deepEqual([told, address(), shown], [['device'], '#/rooms', ['rooms']])
})

test('of two drafts none is dropped while the second still asks', () => {
  const { pages, shown, asked, told, draft, address } = browser('#/rooms/1')
  pages.hold(draft('room'))
  pages.hold(draft('fade'))
  pages.nav('/')
  asked[0]()
  assert.equal(asked.length, 2)
  assert.deepEqual([told, address(), shown, pages.isHeld()], [[], '#/rooms/1', [], true])
  asked[1]()
  assert.deepEqual([told, address(), shown, pages.isHeld()], [['room', 'fade'], '#/', ['dashboard'], false])
})

test('after a stay the first draft asks again', () => {
  const { pages, asked, told, draft } = browser('#/rooms/1')
  pages.hold(draft('room'))
  pages.hold(draft('fade'))
  pages.nav('/')
  asked[0]()
  pages.nav('/devices')
  assert.equal(asked.length, 3)
  assert.deepEqual(told, [])
})

test('a device moved to another address asks about the drafts of its page before the move', () => {
  const { pages, asked, told, draft, address } = browser('#/devices/5')
  const moved: string[] = []
  const move = () => pages.askToLeave('/devices/6', () => moved.push('sent'))
  pages.hold(draft('levels'))
  move()
  assert.deepEqual([asked.length, moved, told, address()], [1, [], [], '#/devices/5'])
  asked[0]()
  assert.deepEqual([moved, told, pages.isHeld()], [['sent'], ['levels'], false])
  move()
  assert.deepEqual([asked.length, moved], [1, ['sent', 'sent']])
})

test('a page that finished its own work leaves without asking about a draft of what is gone', () => {
  const { pages, shown, asked, draft, address } = browser('#/devices/5')
  pages.hold(draft('device'))
  pages.navSettled('/devices')
  assert.deepEqual([asked.length, address(), shown], [0, '#/devices', ['devices']])
})
