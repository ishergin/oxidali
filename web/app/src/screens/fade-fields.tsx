import { useState } from 'preact/hooks'

import { useTyped } from '../components/number-text'
import type { Choice } from '../components/options'
import { Select } from '../components/select'
import { EXTENDED_UNITS, MOST_TIMES, timesOf } from './fade-view'

const NONE = 0
const UNITS: Choice<number>[] = [[NONE, 'none'], ...EXTENDED_UNITS]

export function ExtendedFade({ ms, untold, dirty, change }: { ms: number | null; untold: string | null; dirty?: boolean; change: (ms: number | null) => void }) {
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
          <input class={dirty ? 'num dirty' : 'num'} inputMode="numeric" aria-label={`Extended fade time, 1 to ${MOST_TIMES}`} {...typed} />
          <span class="unit">×</span>
        </>
      )}
      <Select<number | null>
        label="Extended fade time, unit"
        dirty={dirty}
        value={ms === null ? null : unit}
        choices={untold === null ? UNITS : [[null, untold], ...UNITS]}
        pick={(next) => (next === null ? change(null) : set({ times, unit: next }))}
      />
    </>
  )
}
