import type { ComponentChildren } from 'preact'

import { type Tone, noticeLook } from './notice-view'

interface NoticeProps {
  tone: Tone
  title?: string
  action?: ComponentChildren
  children: ComponentChildren
}

export function Notice({ tone, title, action, children }: NoticeProps) {
  return (
    <div {...noticeLook(tone)}>
      <div>
        {title && <b>{title}</b>} {children}
      </div>
      {action}
    </div>
  )
}

export function FieldError({ children }: { children: ComponentChildren }) {
  return (
    <span class="fielderr" role="alert">
      {children}
    </span>
  )
}
