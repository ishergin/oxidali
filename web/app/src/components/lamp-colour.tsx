import { useState } from 'preact/hooks'
import type { CapabilityFlags, ColorTemperatureRange, RuntimeState, TargetStateRequest } from '../api/types'
import { NO_COLOUR, RGB_CHANNELS, RGBWAF_CHANNELS, colourHeld, colourShown, colourToSend, isSetOpen, typedChannel, typing } from './colour-draft'
import { RgbInputs } from './rgb-inputs'
import { CctSlider } from './ui'

export function LampColour({
  capabilities,
  state,
  range,
  block,
  compact = false,
  disabled,
  onTarget,
}: {
  capabilities: CapabilityFlags
  state: RuntimeState
  range?: ColorTemperatureRange | null
  block: string
  compact?: boolean
  disabled?: boolean
  onTarget: (body: TargetStateRequest) => Promise<boolean>
}) {
  const [draft, setDraft] = useState(NO_COLOUR)
  const isSix = capabilities.rgbwaf
  const held = colourHeld(state, isSix)
  const applyRgb = () => {
    const body = colourToSend(draft, held, isSix)
    if (body === null) return
    setDraft(NO_COLOUR)
    void onTarget(body)
  }
  return (
    <>
      {capabilities.cct && (
        <div class={block}>
          <CctSlider
            range={range}
            kelvin={state.color_temperature_kelvin}
            disabled={disabled}
            onCommit={(k) => onTarget({ color_mode: 'cct', color_temperature_kelvin: k })}
          />
        </div>
      )}
      {capabilities.rgb && (
        <div class={block} onInput={() => setDraft(typing)}>
          <RgbInputs
            label="Colour"
            values={colourShown(draft, held)}
            channels={isSix ? RGBWAF_CHANNELS : RGB_CHANNELS}
            disabled={disabled}
            typed={(channel, typed) => setDraft((now) => typedChannel(now, held, channel, typed))}
          />
          <button class={compact ? 'btn sm' : 'btn'} disabled={disabled || !isSetOpen(draft, held, isSix)} onClick={applyRgb}>
            Set
          </button>
        </div>
      )}
    </>
  )
}
