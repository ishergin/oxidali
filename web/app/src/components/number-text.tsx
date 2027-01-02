import type { ComponentChildren, TargetedEvent } from 'preact'
import { useState } from 'preact/hooks'

import { type Typed, typedNumber, typedTime } from '../typed'
import { EditableText } from './ui'

export function useRefusal<T>(held: T, read: (raw: string) => Typed<T>, change: (value: T) => void) {
  const [refused, setRefused] = useState<{ held: T; text: string } | null>(null)
  const take = (raw: string) => {
    const typed = read(raw)
    setRefused('refusal' in typed ? { held, text: typed.refusal } : null)
    if ('value' in typed) change(typed.value)
  }
  const note: ComponentChildren = refused?.held === held && (
    <span class="fielderr" role="alert">
      {refused.text}
    </span>
  )
  return { take, note, forget: () => setRefused(null) }
}

export function useTyped(value: string, read: (raw: string) => void, begin?: () => void) {
  const [typed, type] = useState<string | null>(null)
  return {
    value: typed ?? value,
    onInput: (e: TargetedEvent<HTMLInputElement>) => {
      begin?.()
      type(e.currentTarget.value)
    },
    onChange: (e: TargetedEvent<HTMLInputElement>) => {
      read(e.currentTarget.value)
      type(null)
    },
    onBlur: () => type(null),
  }
}

export function Clock({ label, value, change }: { label: string; value: string; change: (time: string) => void }) {
  const typed = useTyped(value, (raw) => {
    const time = typedTime(raw)
    if (time !== null) change(time)
  })
  return <input class="num time" type="time" aria-label={label} {...typed} />
}

export function Num({
  label,
  value,
  min,
  max,
  step,
  change,
}: {
  label: string
  value: number
  min: number
  max: number
  step?: number
  change: (value: number) => void
}) {
  const { take, note, forget } = useRefusal(value, (raw) => typedNumber(raw, { min, max }), change)
  const typed = useTyped(String(value), take, forget)
  return (
    <>
      <input class="num" type="number" aria-label={label} min={min} max={max} step={step} {...typed} />
      {note}
    </>
  )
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
