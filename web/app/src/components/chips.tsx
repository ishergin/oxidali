import type { ComponentChildren } from 'preact'

import type { Choice } from './options'

interface ChipRow<T> {
  label: string
  choices: readonly Choice<T>[]
  disabled?: boolean
  blocked?: (choice: T) => string | null
}

const unblocked = () => null

function PickChip({ on, why, disabled, press, children }: { on: boolean; why: string | null; disabled?: boolean; press: () => void; children: ComponentChildren }) {
  return (
    <button type="button" class={`selchip${on ? ' on' : ''}`} aria-pressed={on} disabled={disabled || why !== null} title={why ?? undefined} onClick={press}>
      {children}
    </button>
  )
}

export function Chips<T extends string | number | boolean>({ label, choices, on, disabled, blocked = unblocked, pick }: ChipRow<T> & { on: T | null; pick: (choice: T) => void }) {
  return (
    <span class="picks" role="group" aria-label={label}>
      {choices.map(([choice, text]) => (
        <PickChip key={String(choice)} on={choice === on} why={blocked(choice)} disabled={disabled} press={() => choice !== on && pick(choice)}>
          {text}
        </PickChip>
      ))}
    </span>
  )
}

export function ChipSet<T extends string | number>({ label, choices, on, disabled, blocked = unblocked, toggle }: ChipRow<T> & { on: readonly T[]; toggle: (choice: T) => void }) {
  return (
    <span class="picks" role="group" aria-label={label}>
      {choices.map(([choice, text]) => (
        <PickChip key={choice} on={on.includes(choice)} why={blocked(choice)} disabled={disabled} press={() => toggle(choice)}>
          {text}
        </PickChip>
      ))}
    </span>
  )
}
