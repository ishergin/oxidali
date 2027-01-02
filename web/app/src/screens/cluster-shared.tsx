import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'
import { ApiError, api } from '../api/client'
import { Chip } from '../components/ui'
import { errorMessage } from '../toast'
import { type Option, type Refusal, type RefusalScope, type Tone, type Verdict, refusalOf } from './cluster-view'

export function refusalFrom(e: unknown, scope: RefusalScope = 'settings'): Refusal {
  if (e instanceof ApiError) return refusalOf(e.status, e.code, e.message, scope)
  return { field: null, text: errorMessage(e) }
}

function selClass(bad: boolean, dirty: boolean): string {
  if (bad) return 'sel err'
  return dirty ? 'sel dirty' : 'sel'
}

export function Select({
  value,
  options,
  disabled,
  bad,
  dirty = false,
  label,
  onPick,
}: {
  value: number | null
  options: Option[]
  disabled: boolean
  bad: boolean
  dirty?: boolean
  label: string
  onPick: (value: number | null) => void
}) {
  return (
    <select
      class={selClass(bad, dirty)}
      aria-label={label}
      disabled={disabled}
      value={value === null ? '' : String(value)}
      onChange={(e) => {
        const raw = e.currentTarget.value
        onPick(raw === '' ? null : Number(raw))
      }}
    >
      {options.map((o) => (
        <option key={o.label} value={o.value === null ? '' : String(o.value)}>
          {o.label}
        </option>
      ))}
    </select>
  )
}

export function StandbyBanner({ peerUrl, children }: { peerUrl: string | null; children: ComponentChildren }) {
  return (
    <p class="req">
      {children}{' '}
      {peerUrl ? (
        <a href={peerUrl} target="_blank" rel="noopener noreferrer">
          Open the active board
        </a>
      ) : (
        'Open the active board'
      )}{' '}
      to change them.
    </p>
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

export function ApplyBar({
  line,
  dirty,
  busy,
  blocked = false,
  onDiscard,
  onApply,
}: {
  line: string
  dirty: boolean
  busy: boolean
  blocked?: boolean
  onDiscard: () => void
  onApply: () => void
}) {
  return (
    <div class={dirty ? 'footer-bar' : 'footer-bar idle'}>
      <span class="n">{line}</span>
      <span class="spacer" />
      <button class="btn ghost" disabled={busy || !dirty} onClick={onDiscard}>
        Discard
      </button>
      <button class="btn primary" disabled={busy || !dirty || blocked} onClick={onApply}>
        Apply
      </button>
    </div>
  )
}
