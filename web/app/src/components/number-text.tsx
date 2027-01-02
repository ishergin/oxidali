import { useState } from 'preact/hooks'

import type { Typed } from '../typed'
import { EditableText } from './ui'

export function useRefusal<T>(held: T, read: (raw: string) => Typed<T>, change: (value: T) => void) {
  const [refused, setRefused] = useState<{ held: T; text: string } | null>(null)
  const take = (raw: string) => {
    const typed = read(raw)
    setRefused('refusal' in typed ? { held, text: typed.refusal } : null)
    if ('value' in typed) change(typed.value)
  }
  const note = refused?.held === held && (
    <span class="fielderr" role="alert">
      {refused.text}
    </span>
  )
  return { take, note, forget: () => setRefused(null) }
}

export function NumberText<T extends number | null>({
  value,
  read,
  placeholder,
  disabled,
  change,
}: {
  value: T
  read: (raw: string) => Typed<T>
  placeholder?: string
  disabled?: boolean
  change: (value: T) => void
}) {
  const { take, note, forget } = useRefusal(value, read, change)
  return (
    <>
      <EditableText disabled={disabled} value={value === null ? '' : String(value)} placeholder={placeholder} inputMode="numeric" onCommit={take} onCancel={forget} />
      {note}
    </>
  )
}
