interface SearchProps {
  label: string
  placeholder: string
  value: string
  change: (value: string) => void
}

export function Search({ label, placeholder, value, change }: SearchProps) {
  return (
    <input class="search" type="search" aria-label={label} placeholder={placeholder} value={value}
      onInput={(e) => change(e.currentTarget.value)} />
  )
}
