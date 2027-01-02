interface SwitchProps {
  label: string
  on: boolean
  onToggle: () => void
  disabled?: boolean
}

export function Switch({ label, on, onToggle, disabled }: SwitchProps) {
  return (
    <button type="button" class={`switch${on ? ' on' : ''}`} role="switch" aria-checked={on} aria-label={label} disabled={disabled} onClick={onToggle}>
      <span class="knob" />
    </button>
  )
}

export function SwitchLine({ text, label = text, ...rest }: Omit<SwitchProps, 'label'> & { text: string; label?: string }) {
  return (
    <label class="switchline">
      <Switch label={label} {...rest} />
      {text}
    </label>
  )
}

export function TriSwitch({
  label,
  on,
  set,
  disabled,
}: {
  label: string
  on: boolean | null
  set: (enabled: boolean) => void
  disabled?: boolean
}) {
  if (on !== null) return <Switch label={label} on={on} onToggle={() => set(!on)} disabled={disabled} />
  return (
    <span
      class="switch unknown"
      role="group"
      aria-label={`${label}, state never read: disable or enable`}
      title="Nothing proved this state: the left half disables, the right half enables"
    >
      <button type="button" class="half lo" aria-label={`Disable ${label}`} disabled={disabled} onClick={() => set(false)} />
      <button type="button" class="half hi" aria-label={`Enable ${label}`} disabled={disabled} onClick={() => set(true)} />
      <span class="knob" />
    </span>
  )
}
