export function Progress({ label, percent }: { label: string; percent: number | null }) {
  const known = percent === null ? {} : { 'aria-valuenow': percent }
  return (
    <div class={percent === null ? 'bar indet' : 'bar'} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} {...known}>
      <div class="fill" style={percent === null ? undefined : { width: `${percent}%` }} />
    </div>
  )
}
