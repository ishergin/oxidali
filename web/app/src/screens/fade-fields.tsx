import { useState } from 'preact/hooks'

import { EXTENDED_UNITS, MOST_TIMES, timesOf } from './fade-view'
import { useTyped } from './key-fields'

const UNTOLD = ''
const NONE = 0

export interface FadeLook {
  number: string
  by: string
  unit: string
}

export function ExtendedFade({ ms, untold, look, change }: { ms: number | null; untold: string | null; look: FadeLook; change: (ms: number | null) => void }) {
  const [picked, pick] = useState<{ times: number; unit: number } | null>(null)
  const isPicked = picked !== null && picked.times * picked.unit === ms
  const { times, unit } = isPicked ? picked : timesOf(ms ?? NONE)
  const set = (next: { times: number; unit: number }) => {
    pick(next)
    change(next.times * next.unit)
  }
  const typed = useTyped(String(times), (raw) => {
    const count = Math.round(Number(raw))
    if (raw.trim() !== '' && Number.isFinite(count)) set({ times: Math.min(MOST_TIMES, Math.max(1, count)), unit })
  })
  return (
    <>
      {ms !== null && ms !== NONE && (
        <>
          <input class={look.number} inputMode="numeric" aria-label={`Extended fade time, 1 to ${MOST_TIMES}`} {...typed} />
          <span class={look.by}>×</span>
        </>
      )}
      <select
        class={look.unit}
        aria-label="Extended fade time, unit"
        value={ms === null ? UNTOLD : String(unit)}
        onChange={(e) => (e.currentTarget.value === UNTOLD ? change(null) : set({ times, unit: Number(e.currentTarget.value) }))}
      >
        {untold !== null && <option value={UNTOLD}>{untold}</option>}
        <option value={String(NONE)}>none</option>
        {EXTENDED_UNITS.map(([value, text]) => (
          <option key={value} value={String(value)}>
            {text}
          </option>
        ))}
      </select>
    </>
  )
}
