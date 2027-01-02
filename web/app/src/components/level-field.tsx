import type { Ref } from 'preact'

import { LEVEL_MAX, lightShare } from '../format'
import { Num } from './number-text'

export function LevelField({
  label,
  level,
  least,
  set,
  slider,
  dirty,
  unit = lightShare(level),
}: {
  label: string
  level: number
  least: number
  set: (level: number) => void
  slider?: Ref<HTMLInputElement>
  dirty?: boolean
  unit?: string
}) {
  return (
    <>
      <input
        type="range"
        class="slider mini"
        min={least}
        max={LEVEL_MAX}
        value={level}
        ref={slider}
        aria-label={label}
        style={`--pct:${(level / LEVEL_MAX) * 100}%`}
        onInput={(e) => set(Number(e.currentTarget.value))}
      />
      <Num label={`${label}, ${least} to ${LEVEL_MAX}`} value={level} min={least} max={LEVEL_MAX} dirty={dirty} change={set} />
      <span class="unit">{unit}</span>
    </>
  )
}
