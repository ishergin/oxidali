import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'
import { ApiError, api } from '../api/client'
import { Notice } from '../components/notice'
import { Chip } from '../components/ui'
import { errorMessage } from '../toast'
import { type Refusal, type RefusalScope, type Tone, type Verdict, refusalOf } from './cluster-view'

export function refusalFrom(e: unknown, scope: RefusalScope = 'settings'): Refusal {
  if (e instanceof ApiError) return refusalOf(e.status, e.code, e.message, scope)
  return { field: null, text: errorMessage(e) }
}

export function StandbyBanner({ peerUrl, children }: { peerUrl: string | null; children: ComponentChildren }) {
  return (
    <Notice tone="warning">
      {children}{' '}
      {peerUrl ? (
        <a href={peerUrl} target="_blank" rel="noopener noreferrer">
          Open the active board
        </a>
      ) : (
        'Open the active board'
      )}{' '}
      to change them.
    </Notice>
  )
}

export function usePeerUrl(readOnly: boolean): string | null {
  const [peer, setPeer] = useState<string | null>(null)
  useEffect(() => {
    if (!readOnly) return
    api
      .redundancySettings()
      .then((r) => setPeer(r.peer_url || null))
      .catch(() => setPeer(null))
  }, [readOnly])
  return peer
}

export function useNewNodes(nodes: number[], onNew: (fresh: number[]) => void) {
  const known = useRef<Set<number> | null>(null)
  const key = nodes.join(',')
  useEffect(() => {
    const before = known.current
    known.current = new Set(nodes)
    const fresh = before ? nodes.filter((n) => !before.has(n)) : []
    if (fresh.length > 0) onNew(fresh)
  }, [key])
}

const CHIP: Record<Tone, string> = { plain: 'muted', ok: 'ok', warn: 'warn', err: 'err' }

export function VerdictChip({ v }: { v: Verdict }) {
  return <Chip cls={CHIP[v.tone]}>{v.text}</Chip>
}

export function Dim({ on, children }: { on: boolean; children: ComponentChildren }) {
  return on ? <div class="ro">{children}</div> : <>{children}</>
}

