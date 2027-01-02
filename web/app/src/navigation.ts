import { routeHolds } from './route-hold.js'
import { type Route, routeOf } from './routes.js'

export type Path = `/${string}`

export interface AddressBar {
  hash: () => string
  go: (hash: string) => void
  putBack: (hash: string) => void
  show: (route: Route) => void
}

export function navigation(bar: AddressBar) {
  const holds = routeHolds()
  let shown = bar.hash()
  const show = (hash: string) => {
    shown = hash
    bar.show(routeOf(hash))
  }
  const nav = (path: Path) => bar.go(`#${path}`)
  return {
    hold: holds.add,
    isHeld: holds.isHeld,
    arrived: () => {
      const wanted = bar.hash()
      const to = routeOf(wanted)
      if (wanted === shown || holds.whoAsks(to) === null) return show(wanted)
      bar.putBack(shown || '#/')
      holds.askInTurn(to, () => bar.go(wanted))
    },
    nav,
    askToLeave: (path: Path, go: () => void) => holds.askInTurn(routeOf(`#${path}`), go),
    navSettled: (path: Path) => {
      holds.clear()
      nav(path)
    },
  }
}
