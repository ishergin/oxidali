export function RemoveRow({ label, disabled, remove }: { label: string; disabled?: boolean; remove: () => void }) {
  return (
    <button type="button" class="x" aria-label={label} disabled={disabled} onClick={remove}>
      ×
    </button>
  )
}
