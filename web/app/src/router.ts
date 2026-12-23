import { signal } from '@preact/signals'

import { type Route, routeOf } from './routes'

export type { Route }

export type AskToLeave = (go: () => void) => void

export const route = signal<Route>(routeOf(location.hash))

let shown = location.hash
let held: AskToLeave | null = null

export function holdRoute(ask: AskToLeave | null) {
  held = ask
}

function show(hash: string) {
  shown = hash
  route.value = routeOf(hash)
}

window.addEventListener('hashchange', () => {
  const wanted = location.hash
  if (held === null || wanted === shown) return show(wanted)
  history.replaceState(null, '', shown || '#/')
  held(() => {
    location.hash = wanted
  })
})

window.addEventListener('beforeunload', (event) => {
  if (held !== null) event.preventDefault()
})

export function nav(path: string) {
  location.hash = `#${path}`
}
