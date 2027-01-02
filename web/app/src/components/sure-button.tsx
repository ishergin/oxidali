import { tapLabel } from './confirm-tap'

interface SureButtonProps {
  word: string
  of?: string
  sure: boolean
  tap: () => void
  removes?: boolean
  small?: boolean
  disabled?: boolean
  title?: string
}

export function SureButton({ word, of, sure, tap, removes = true, small, disabled, title }: SureButtonProps) {
  const label = tapLabel(word, sure)
  const look = sure ? ' sure' : removes ? ' ghost danger' : ''
  return (
    <button type="button" class={`btn${small ? ' sm' : ''}${look}`} aria-label={of && `${label} ${of}`} title={title} disabled={disabled} onClick={tap}>
      {label}
    </button>
  )
}
