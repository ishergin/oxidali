import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputInstance } from '../api/types'
import { LevelSlider } from '../components/ui'
import { ADAPTER } from '../format'
import { notify, whyNotDone } from '../toast'
import { Row } from './input-rows'
import { BRIGHTNESS_MAX, type Brightness, brightnessText, sameOnEvery, withLeds } from './key-indicator-view'

const BRIGHTNESSES: readonly (readonly [Brightness, string, string])[] = [
  ['active_brightness', 'Brightness when lit', 'The same for every key.'],
  ['inactive_brightness', 'Brightness when dark', 'Above zero the keys can be found at night.'],
]
const KEYS_DIFFER = 'The keys differ now: moving this sets them all.'

async function setOnEvery(short: number, keys: readonly InputInstance[], change: Partial<Record<Brightness, number>>): Promise<string | null> {
  for (const { instance_number: instance } of keys) {
    const why = await whyNotDone(() => api.configureInputFeedback(ADAPTER, short, instance, change), () => true)
    if (why !== null) return why
  }
  return null
}

export function BrightnessRows({
  short,
  instances,
  disabled,
  reload,
}: {
  short: number
  instances: readonly InputInstance[]
  disabled: boolean
  reload: () => Promise<unknown>
}) {
  const [busy, setBusy] = useState(false)
  const keys = withLeds(instances)
  if (keys.length === 0) return null
  const commit = async (which: Brightness, title: string, value: number) => {
    setBusy(true)
    const why = await setOnEvery(short, keys, { [which]: value })
    notify(title, why === null ? 'succeeded' : 'failed', why ?? `${brightnessText(value)} on every key`)
    await reload()
    setBusy(false)
    return why === null
  }
  return (
    <>
      {BRIGHTNESSES.map(([which, title, hint]) => {
        const values = keys.map(({ feedback }) => feedback[which])
        const held = sameOnEvery(values)
        const differ = held === null && !values.includes(null)
        return (
          <Row controls key={which} k={title} hint={differ ? KEYS_DIFFER : hint}>
            <LevelSlider
              value={held ?? values[0] ?? 0}
              max={BRIGHTNESS_MAX}
              readout
              text={(value) => (values.includes(null) && value === 0 ? brightnessText(null) : brightnessText(value))}
              label={title}
              disabled={disabled || busy}
              onCommit={(value) => commit(which, title, value)}
            />
          </Row>
        )
      })}
    </>
  )
}
