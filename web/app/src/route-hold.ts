import type { Route } from './routes.js'

export type AskToLeave = (go: () => void) => void

export interface Hold {
  ask: AskToLeave
  stays: (to: Route) => boolean
  drop: () => void
}

export const staysNowhere = () => false

export const staysOn = (name: Route['name'], params: Record<string, string> = {}) => (to: Route) =>
  to.name === name && Object.entries(params).every(([key, value]) => to.params[key] === value)

export function routeHolds() {
  let held: readonly Hold[] = []
  const whoAsks = (to: Route, agreed: readonly Hold[] = []) => held.find((hold) => !agreed.includes(hold) && !hold.stays(to)) ?? null
  const askInTurn = (to: Route, go: () => void, agreed: readonly Hold[] = []): void => {
    const next = whoAsks(to, agreed)
    if (next) return next.ask(() => askInTurn(to, go, [...agreed, next]))
    held = held.filter((hold) => !agreed.includes(hold))
    agreed.forEach((hold) => hold.drop())
    go()
  }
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
    whoAsks,
    askInTurn,
  }
}
