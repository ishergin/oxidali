import { signal } from '@preact/signals'

import { type Hold, routeHolds } from './route-hold'
import { type Route, routeOf } from './routes'

export type { Route }

export const route = signal<Route>(routeOf(location.hash))

let shown = location.hash
const holds = routeHolds()

export const holdRoute = (hold: Hold) => holds.add(hold)
export const releaseRoute = holds.clear

function show(hash: string) {
  shown = hash
  route.value = routeOf(hash)
}

window.addEventListener('hashchange', () => {
  const wanted = location.hash
  const asks = wanted === shown ? null : holds.whoAsks(routeOf(wanted))
  if (asks === null) return show(wanted)
  history.replaceState(null, '', shown || '#/')
  asks.ask(() => {
    location.hash = wanted
  })
})

window.addEventListener('beforeunload', (event) => {
  if (holds.isHeld()) event.preventDefault()
})

export function nav(path: string) {
  location.hash = `#${path}`
}
