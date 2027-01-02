import type { ComponentChildren } from 'preact'

import { readingOf } from './loaded-view'
import { Notice } from './notice'

interface LoadedProps {
  what: string
  data: unknown
  error: string | null
  children?: ComponentChildren
}

export function Loaded({ what, data, error, children }: LoadedProps) {
  const reading = readingOf(what, data !== null && data !== undefined, error)
  if (reading.kind !== 'read') {
    return (
      <div class="empty" role={reading.kind === 'failed' ? 'alert' : 'status'}>
        {reading.text}
      </div>
    )
  }
  return (
    <>
      {reading.stale && <Notice tone="warning">{reading.stale}</Notice>}
      {children}
    </>
  )
}
