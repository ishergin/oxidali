import { signal } from '@preact/signals'

import { type Route, routeOf } from './routes'

export type { Route }

export const route = signal<Route>(routeOf(location.hash))

window.addEventListener('hashchange', () => {
  route.value = routeOf(location.hash)
})

export function nav(path: string) {
  location.hash = `#${path}`
}
