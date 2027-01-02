import { useState } from 'preact/hooks'
import { NumberText } from '../components/number-text'

import type { Choice } from '../components/options'
import { Select } from '../components/select'
import { typedNumber } from '../typed'
import { EXTENDED_UNITS, MOST_TIMES, timesOf } from './fade-view'

const NONE = 0
const TIMES = { min: 1, max: MOST_TIMES }
const UNITS: Choice<number>[] = [[NONE, 'none'], ...EXTENDED_UNITS]

export function ExtendedFade({ ms, untold, dirty, change }: { ms: number | null; untold: string | null; dirty?: boolean; change: (ms: number | null) => void }) {
  const [picked, pick] = useState<{ times: number; unit: number } | null>(null)
  const isPicked = picked !== null && picked.times * picked.unit === ms
  const { times, unit } = isPicked ? picked : timesOf(ms ?? NONE)
  const set = (next: { times: number; unit: number }) => {
    pick(next)
    change(next.times * next.unit)
  }
  return (
    <>
      {ms !== null && ms !== NONE && (
        <>
          <NumberText
            label="Extended fade time, how many"
            value={times}
            read={(raw) => typedNumber(raw, TIMES)}
            dirty={dirty}
            change={(count) => set({ times: count, unit })}
          />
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
