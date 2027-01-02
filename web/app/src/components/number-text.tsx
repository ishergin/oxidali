import type { ComponentChildren, TargetedEvent } from 'preact'
import { useState } from 'preact/hooks'

import { type Typed, typedNumber, typedTime } from '../typed'
import { FieldError } from './notice'
import { EditableText } from './ui'

function useRefusal<T>(held: T, read: (raw: string) => Typed<T>, change: (value: T) => void, heard?: (typed: Typed<T> | null) => void) {
  const [refused, setRefused] = useState<{ held: T; text: string } | null>(null)
  const take = (raw: string) => {
    const typed = read(raw)
    setRefused('refusal' in typed ? { held, text: typed.refusal } : null)
    heard?.(typed)
    if ('value' in typed) change(typed.value)
  }
  const forget = () => {
    setRefused(null)
    heard?.(null)
  }
  const note: ComponentChildren = refused?.held === held && <FieldError>{refused.text}</FieldError>
  return { take, note, forget }
}

function useTyped(value: string, read: (raw: string) => void, begin?: () => void) {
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
  dirty,
  change,
}: {
  label: string
  value: number
  min: number
  max: number
  step?: number
  dirty?: boolean
  change: (value: number) => void
}) {
  const { take, note, forget } = useRefusal(value, (raw) => typedNumber(raw, { min, max }), change)
  const typed = useTyped(String(value), take, forget)
  return (
    <>
      <input class={dirty ? 'num dirty' : 'num'} type="number" aria-label={label} min={min} max={max} step={step} {...typed} />
      {note}
    </>
  )
}

export function NumberText<T>({
  label,
  value,
  text = value === null ? '' : String(value),
  read,
  placeholder,
  disabled,
  dirty,
  wide,
  inputMode = 'numeric',
  change,
  heard,
}: {
  label: string
  value: T
  text?: string
  read: (raw: string) => Typed<T>
  placeholder?: string
  disabled?: boolean
  dirty?: boolean
  wide?: boolean
  inputMode?: 'numeric' | 'decimal'
  change: (value: T) => void
  heard?: (typed: Typed<T> | null) => void
}) {
  const { take, note, forget } = useRefusal(value, read, change, heard)
  return (
    <>
      <EditableText
        label={label}
        cls={`num${wide ? ' wide' : ''}${dirty ? ' dirty' : ''}`}
        disabled={disabled}
        value={text}
        placeholder={placeholder}
        inputMode={inputMode}
        onCommit={take}
        onCancel={forget}
      />
      {note}
    </>
  )
}
