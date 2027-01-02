import { signal } from '@preact/signals'

import { navigation } from './navigation'
import { type Route, routeOf } from './routes'

export type { Route }

export const route = signal<Route>(routeOf(location.hash))

const pages = navigation({
  hash: () => location.hash,
  go: (hash) => {
    location.hash = hash
  },
  putBack: (hash) => history.replaceState(null, '', hash),
  show: (next) => {
    route.value = next
  },
})

export const holdRoute = pages.hold
export const nav = pages.nav
export const askToLeave = pages.askToLeave
export const navSettled = pages.navSettled

window.addEventListener('hashchange', pages.arrived)

window.addEventListener('beforeunload', (event) => {
  if (pages.isHeld()) event.preventDefault()
})
