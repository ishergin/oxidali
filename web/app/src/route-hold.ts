import type { Route } from './routes.js'

export type AskToLeave = (go: () => void) => void

export interface Hold {
  ask: AskToLeave
  stays: (to: Route) => boolean
}

export const staysNowhere = () => false

export const staysOn = (name: Route['name'], params: Record<string, string> = {}) => (to: Route) =>
  to.name === name && Object.entries(params).every(([key, value]) => to.params[key] === value)

export function routeHolds() {
  let held: readonly Hold[] = []
  return {
    add: (hold: Hold) => {
      held = [...held, hold]
      return () => {
        held = held.filter((one) => one !== hold)
      }
    },
    clear: () => {
      held = []
    },
    isHeld: () => held.length > 0,
    whoAsks: (to: Route) => held.find(({ stays }) => !stays(to)) ?? null,
  }
}
