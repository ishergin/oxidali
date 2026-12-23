export type RequestKind = 'explicit' | 'periodic' | 'event'

export async function refreshAfterWrite<T extends object>(
  saved: T | void,
  publish: (value: T) => void,
  reload: () => Promise<void>,
): Promise<void> {
  if (saved) publish(saved)
  else await reload()
}

export type LatestRequestGate = {
  begin: () => number
  pending: () => boolean
  finish: (generation: number, failed: boolean) => void
  failed: () => boolean
  invalidate: () => void
  isCurrent: (generation: number) => boolean
  follow: (run: Promise<void>) => void
  newest: () => Promise<void>
}

export function createLatestRequestGate(): LatestRequestGate {
  let generation = 0
  let pending = false
  let failed = false
  let newest: Promise<void> = Promise.resolve()
  return {
    begin: () => {
      pending = true
      return ++generation
    },
    pending: () => pending,
    failed: () => failed,
    finish: (candidate, failure) => {
      if (candidate !== generation) return
      pending = false
      failed = failure
    },
    invalidate: () => {
      generation += 1
      pending = false
      failed = false
      newest = Promise.resolve()
    },
    isCurrent: (candidate) => candidate === generation,
    follow: (run) => {
      newest = run
    },
    newest: () => newest,
  }
}

export async function runLatestRequest<T>(
  gate: LatestRequestGate,
  request: () => Promise<T>,
  accept: (value: T) => void,
  reject: (error: unknown) => void,
  kind: RequestKind = 'explicit',
  canRefresh: () => boolean = () => true,
): Promise<void> {
  if (kind === 'periodic' && gate.pending()) return gate.newest()
  if (kind === 'event' && gate.pending()) {
    const previous = gate.newest()
    await previous
    if (previous !== gate.newest()) return
  }
  if (kind === 'event' && !canRefresh()) return
  const generation = gate.begin()
  const run = (async () => {
    let failed = false
    try {
      const value = await request()
      if (gate.isCurrent(generation)) accept(value)
    } catch (error) {
      failed = true
      if (gate.isCurrent(generation)) reject(error)
    } finally {
      gate.finish(generation, failed)
    }
  })()
  gate.follow(run)
  let waited = run
  await run
  for (let next = gate.newest(); next !== waited; next = gate.newest()) {
    waited = next
    await next
  }
}
