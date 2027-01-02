import assert from 'node:assert/strict'
import test from 'node:test'

import { navigation } from '../src/navigation.js'
import { type Hold, staysNowhere } from '../src/route-hold.js'

function browser(hash: string) {
  const shown: string[] = []
  const asked: (() => void)[] = []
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
  const draft: Hold = { ask: (go) => asked.push(go), stays: staysNowhere }
  return { pages, shown, asked, draft, address: () => hash }
}

test('a page with a draft asks before the person goes, and the address stays', () => {
  const { pages, shown, asked, draft, address } = browser('#/devices/5')
  pages.hold(draft)
  pages.nav('/rooms')
  assert.deepEqual([asked.length, address(), shown], [1, '#/devices/5', []])
})

test('a page that finished its own work leaves without asking about a draft of what is gone', () => {
  const { pages, shown, asked, draft, address } = browser('#/devices/5')
  pages.hold(draft)
  pages.navSettled('/devices')
  assert.deepEqual([asked.length, address(), shown], [0, '#/devices', ['devices']])
})
