import type { ComponentChildren } from 'preact'
import { useEffect, useState } from 'preact/hooks'

import type { Hold } from '../route-hold'
import { type DraftKind, type DraftState, edited, ended, sendDraft, sending } from './draft-flow'
import { useLeaveGuard } from './leave-guard'

export interface DraftOptions<D> {
  kind: DraftKind<D>
  what: string
  latest: readonly unknown[]
  pending: (edits: D) => D
  reload: () => Promise<unknown>
  stays?: Hold['stays']
}

export interface DraftFlow<D> {
  edits: D
  isDirty: boolean
  busy: boolean
  change: (next: (now: D) => D) => void
  discard: () => void
  save: (send: (sent: D) => Promise<boolean>) => Promise<boolean>
  leaveBar: ComponentChildren
}

export function useDraft<D>({ kind, what, latest, pending, reload, stays }: DraftOptions<D>): DraftFlow<D> {
  const [state, setState] = useState<DraftState<D>>({ edits: kind.none, sent: null })
  const { edits } = state
  const busy = state.sent !== null
  const isDirty = !kind.isEmpty(edits)
  const change = (next: (now: D) => D) => setState((now) => edited(now, next(now.edits), pending))
  const discard = () => setState((now) => ({ ...now, edits: kind.none }))
  const [, leaveBar] = useLeaveGuard(isDirty ? what : null, discard, stays)
  useEffect(() => change((now) => now), [...latest, busy])
  const save = (send: (sent: D) => Promise<boolean>) => {
    setState(sending)
    return sendDraft({
      send: () => send(edits),
      reload,
      end: (isWritten) => setState((now) => ended(now, kind, isWritten)),
    })
  }
  return { edits, isDirty, busy, change, discard, save, leaveBar }
}
