import type { ComponentChildren } from 'preact'

import { type SaveWord, saveView } from './save-view'

export interface SaveProps {
  busy: boolean
  unsaved: boolean
  save: () => void
  discard?: () => void
  closed?: boolean
  word?: SaveWord
  away?: 'Discard' | 'Cancel'
  count?: number
  why?: string
}

export function SaveActions({ busy, unsaved, save, discard, closed = !unsaved, word = 'Save', away = 'Discard', count = 0, why }: SaveProps) {
  const { isDiscardOpen, isSaveOpen, label } = saveView({ unsaved, closed }, busy, word, count)
  return (
    <>
      {discard && (
        <button type="button" class="btn ghost" disabled={!isDiscardOpen} onClick={discard}>
          {away}
        </button>
      )}
      <button type="button" class="btn primary" disabled={!isSaveOpen} title={why} aria-live="polite" onClick={save}>
        {label}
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
