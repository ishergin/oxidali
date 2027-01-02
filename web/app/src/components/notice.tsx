import type { ComponentChildren } from 'preact'

import { type Tone, noticeLook } from './notice-view'

export function Notice({ tone, children }: { tone: Tone; children: ComponentChildren }) {
  return <div {...noticeLook(tone)}>{children}</div>
}
