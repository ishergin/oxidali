import type { ComponentChildren } from 'preact'

const DOING = { Save: 'Saving…', Apply: 'Applying…', Add: 'Adding…', Change: 'Changing…' }

export interface SaveProps {
  busy: boolean
  unsaved: boolean
  save: () => void
  discard?: () => void
  closed?: boolean
  word?: keyof typeof DOING
  away?: 'Discard' | 'Cancel'
  count?: number
  why?: string
}

export function SaveActions({ busy, unsaved, save, discard, closed = !unsaved, word = 'Save', away = 'Discard', count = 0, why }: SaveProps) {
  return (
    <>
      {discard && (
        <button type="button" class="btn ghost" disabled={busy || !unsaved} onClick={discard}>
          {away}
        </button>
      )}
      <button type="button" class="btn primary" disabled={busy || closed} title={why} aria-live="polite" onClick={save}>
        {busy ? DOING[word] : count > 0 ? `${word} (${count})` : word}
      </button>
    </>
  )
}

export function ApplyBar({ children, ...actions }: Omit<SaveProps, 'word' | 'away'> & { children: ComponentChildren }) {
  return (
    <div class="footer-bar">
      <span class="n">{children}</span>
      <span class="footacts">
        <SaveActions word="Apply" {...actions} />
      </span>
    </div>
  )
}

export function SaveFoot({ children, ...actions }: SaveProps & { children?: ComponentChildren }) {
  return (
    <div class="foot">
      {children}
      <span class="footacts">
        <SaveActions {...actions} />
      </span>
    </div>
  )
}
