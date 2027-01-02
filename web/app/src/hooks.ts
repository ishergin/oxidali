import { useCallback, useEffect, useRef, useState } from 'preact/hooks'
import { type Sent, sendLine } from './last-sent'
import { createLatestRequestGate, refreshAfterWrite, runLatestRequest, type RequestKind } from './latest-request'

import { connection, subscribe, type WsChannel, type WsEvent } from './api/ws'
import { mutateBusy, notify } from './toast'

export const DEFAULT_POLL_MS = 5000

export const RECONCILE_MS = 60_000

const REFETCH_DEBOUNCE_MS = 150

const REFETCH_MIN_GAP_MS = 1000

export function usePoll<T>(
  fetcher: () => Promise<T>,
  intervalMs: number = DEFAULT_POLL_MS,
  deps: unknown[] = [],
) {
  const [data, setData] = useState<T | null>(null)
  const [error, setError] = useState<string | null>(null)
  const alive = useRef(true)
  const requests = useRef(createLatestRequestGate())
  const fetcherRef = useRef(fetcher)
  fetcherRef.current = fetcher

  const accept = useCallback((value: T) => {
    if (!alive.current) return
    setData(value)
    setError(null)
  }, [])
  const publish = useCallback((value: T) => {
    requests.current.invalidate()
    accept(value)
  }, [accept])

  const read = useCallback(async (kind: RequestKind) => {
    await runLatestRequest(
      requests.current,
      () => fetcherRef.current(),
      accept,
      (cause) => {
        if (alive.current) setError(cause instanceof Error ? cause.message : String(cause))
      },
      kind,
      () => !document.hidden,
    )
  }, [accept])
  const reload = useCallback(() => read('explicit'), [read])
  const refreshOnEvent = useCallback(() => read('event'), [read])

  useEffect(() => {
    alive.current = true
    setData(null)
    setError(null)
    void reload()
    const onVisible = () => {
      if (!document.hidden) void reload()
    }
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      alive.current = false
      requests.current.invalidate()
      document.removeEventListener('visibilitychange', onVisible)
    }
  }, [reload, ...deps])

  useEffect(() => {
    const id = setInterval(() => {
      if (!document.hidden) void read('periodic')
    }, intervalMs)
    return () => clearInterval(id)
  }, [intervalMs, read])

  return { data, error, reload, refreshOnEvent, publish, readFailed: requests.current.failed }
}

export function useLive<T>(
  fetcher: () => Promise<T>,
  channels: WsChannel[],
  options: {
    intervalMs?: number
    deps?: unknown[]
    onEvent?: (event: WsEvent) => boolean | void
  } = {},
) {
  const { intervalMs = DEFAULT_POLL_MS, deps = [], onEvent } = options
  const state = connection.value
  const live = state === 'live'
  const poll = usePoll(fetcher, live ? RECONCILE_MS : intervalMs, deps)
  const { reload, refreshOnEvent } = poll
  const onEventRef = useRef(onEvent)
  onEventRef.current = onEvent
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const lastReload = useRef(0)
  const key = channels.join(',')

  const previousState = useRef(state)
  useEffect(() => {
    const before = previousState.current
    previousState.current = state
    if (state !== 'live' || before === 'live' || before === 'connecting') return
    if (document.hidden) return
    lastReload.current = Date.now()
    void reload()
  }, [state, reload])

  useEffect(() => {
    if (!channels.length) return
    const scheduleReload = () => {
      if (timer.current) return
      const since = Date.now() - lastReload.current
      const wait = Math.max(REFETCH_DEBOUNCE_MS, REFETCH_MIN_GAP_MS - since)
      timer.current = setTimeout(() => {
        timer.current = null
        if (document.hidden) return
        lastReload.current = Date.now()
        void refreshOnEvent()
      }, wait)
    }
    const dispose = subscribe(channels, (event) => {
      if (onEventRef.current?.(event) === true) return
      if (!document.hidden) scheduleReload()
    })
    const cancelPending = () => {
      if (timer.current) clearTimeout(timer.current)
      timer.current = null
    }
    document.addEventListener('visibilitychange', cancelPending)
    return () => {
      dispose()
      document.removeEventListener('visibilitychange', cancelPending)
      cancelPending()
    }
  }, [key, refreshOnEvent])

  return poll
}

export interface SettingsDraft<T> {
  data: T | null
  error: string | null
  busy: boolean
  save: (title: string, send: () => Promise<T | void>) => Promise<void>
  withBusy: (fn: () => Promise<void>) => Promise<void>
}

export function useSettingsDraft<T extends object>(fetcher: () => Promise<T>): SettingsDraft<T> {
  const { data, error, reload, publish, readFailed } = usePoll(fetcher)
  const [busy, setBusy] = useState(false)

  const save: SettingsDraft<T>['save'] = async (title, send) => {
    await mutateBusy(title, setBusy, async () => {
      await refreshAfterWrite(await send(), publish, reload)
      if (readFailed()) notify(title, 'info', 'Saved. Could not refresh settings. Retrying automatically.')
      else notify(title, 'succeeded', 'Applied')
    })
  }

  const withBusy = async (fn: () => Promise<void>) => {
    setBusy(true)
    try {
      await fn()
    } finally {
      setBusy(false)
    }
  }

  return {
    data,
    error,
    busy,
    save,
    withBusy,
  }
}

export function useLastSent<T>(read: T) {
  const [sent, setSent] = useState<Sent<T> | null>(null)
  const [line] = useState(() => sendLine<T>(setSent))
  return {
    shown: sent === null ? read : sent.value,
    send: (change: (base: T) => T, write: (value: T) => Promise<unknown>) =>
      void line.send(change(line.base(read)), write),
  }
}

export function useSnapshotFrames<T>(eventType: string) {
  const [latest, setLatest] = useState<T | null>(null)
  const live = connection.value === 'live'

  useEffect(() => {
    if (!live) setLatest(null)
  }, [live])

  const consume = useCallback(
    (event: WsEvent): boolean => {
      if (event.type !== eventType) return false
      setLatest(event.payload as T)
      return true
    },
    [eventType],
  )

  return { latest: live ? latest : null, consume }
}

export function useTick(intervalMs: number, on = true): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!on) return
    const id = setInterval(() => {
      if (!document.hidden) setNow(Date.now())
    }, intervalMs)
    return () => clearInterval(id)
  }, [intervalMs, on])
  return now
}
