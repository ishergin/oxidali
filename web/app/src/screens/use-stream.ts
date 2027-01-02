import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks'

import { subscribe, type WsChannel, type WsEvent } from '../api/ws'
import { isAtBottom } from './follow-scroll'
import { type Stream, type StreamRow, streamView } from './stream-rows'

export interface Heard<S> {
  lost: number
  next?: (stream: S) => S
}

function useHeard<S>(channel: WsChannel, empty: S, read: (event: WsEvent) => Heard<S> | null) {
  const [running, setRunning] = useState(false)
  const [stream, setStream] = useState(empty)
  const [dropped, setDropped] = useState(0)
  const latest = useRef(read)
  latest.current = read
  useEffect(() => {
    if (!running) return undefined
    return subscribe([channel], (event) => {
      const heard = latest.current(event)
      if (!heard) return
      if (heard.lost > 0) setDropped((lost) => lost + heard.lost)
      if (heard.next) setStream(heard.next)
    })
  }, [running])
  const empties = () => {
    setStream(empty)
    setDropped(0)
  }
  return { running, setRunning, stream, dropped, empties }
}

function useFollow<T>(rows: readonly StreamRow<T>[], isShown: (item: T) => boolean, filter: readonly unknown[]) {
  const [follow, setFollow] = useState(true)
  const listRef = useRef<HTMLDivElement | null>(null)
  const anchor = useRef<number | null>(null)
  const view = useMemo(() => streamView(rows, isShown, anchor.current), [rows, follow, ...filter])
  useLayoutEffect(() => {
    const el = listRef.current
    if (follow && el) el.scrollTop = el.scrollHeight
  }, [view.rendered, follow])
  const newest = () => view.shown.at(-1)?.id ?? null
  const setFollowing = (on: boolean) => {
    anchor.current = on ? null : newest()
    setFollow(on)
  }
  const onScroll = ({ currentTarget }: Event) => {
    const el = currentTarget as HTMLDivElement
    const atBottom = isAtBottom(el.scrollHeight, el.scrollTop, el.clientHeight)
    anchor.current = atBottom ? null : (anchor.current ?? newest())
    setFollow(atBottom)
  }
  return { view, follow, setFollowing, listRef, onScroll }
}

export function useStream<T, S extends Stream<T>>({ channel, empty, read, isShown, filter }: {
  channel: WsChannel
  empty: S
  read: (event: WsEvent) => Heard<S> | null
  isShown: (item: T) => boolean
  filter: readonly unknown[]
}) {
  const { empties, ...heard } = useHeard(channel, empty, read)
  const following = useFollow<T>(heard.stream.rows, isShown, filter)
  const clear = () => {
    empties()
    following.setFollowing(true)
  }
  return { ...heard, ...following, clear }
}
