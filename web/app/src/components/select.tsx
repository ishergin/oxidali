import { type Choice, optionCode, type OptionGroup, valueOf } from './options'

interface SelectProps<T> {
  label: string
  value: T
  choices?: readonly Choice<T>[]
  groups?: readonly OptionGroup<T>[]
  small?: boolean
  dirty?: boolean
  bad?: boolean
  disabled?: boolean
  pick: (choice: T) => void
}

function Options<T>({ groups }: { groups: readonly OptionGroup<T>[] }) {
  return (
    <>
      {groups
        .filter(({ options }) => options.length > 0)
        .map(({ label, options }) => (
          <optgroup key={label} label={label}>
            {options.map((option) => (
              <option key={optionCode(option.value)} value={optionCode(option.value)} disabled={option.off}>
                {option.label}
              </option>
            ))}
          </optgroup>
        ))}
    </>
  )
}

export function Select<T>({ label, value, choices = [], groups = [], small, dirty, bad, disabled, pick }: SelectProps<T>) {
  const held = optionCode(value)
  return (
    <select
      class={`sel${small ? ' sm' : ''}${dirty ? ' dirty' : ''}`}
      aria-label={label}
      aria-invalid={bad}
      value={held}
      disabled={disabled}
      onChange={(e) => {
        const picked = valueOf(e.currentTarget.value, choices, groups)
        e.currentTarget.value = held
        if (picked) pick(picked.value)
      }}
    >
      {choices.map(([choice, text]) => (
        <option key={optionCode(choice)} value={optionCode(choice)}>
          {text}
        </option>
      ))}
      <Options groups={groups} />
    </select>
  )
}
