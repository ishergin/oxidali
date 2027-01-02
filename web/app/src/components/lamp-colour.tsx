import { useState } from 'preact/hooks'
import type { CapabilityFlags, ColorTemperatureRange, RuntimeState, TargetStateRequest } from '../api/types'
import { type RgbwafChannel, RgbInputs } from './rgb-inputs'
import { CctSlider } from './ui'

const SIX: readonly RgbwafChannel[] = ['r', 'g', 'b', 'w', 'a', 'f']
const THREE: readonly RgbwafChannel[] = ['r', 'g', 'b']

function rgbShown(state: RuntimeState): Record<RgbwafChannel, number> {
  const { rgb, waf } = state
  return {
    r: rgb?.r ?? 0,
    g: rgb?.g ?? 0,
    b: rgb?.b ?? 0,
    w: waf?.w ?? 0,
    a: waf?.a ?? 0,
    f: waf?.f ?? 0,
  }
}

function rgbBody(six: boolean, values: number[]): TargetStateRequest {
  const [r, g, b, w, a, f] = values
  return six ? { color_mode: 'rgbwaf', rgbwaf: { r, g, b, w, a, f } } : { color_mode: 'rgb', rgb: { r, g, b } }
}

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
  const [draft, setDraft] = useState<Record<RgbwafChannel, number> | null>(null)
  const six = capabilities.rgbwaf
  const channels = six ? SIX : THREE
  const values = draft ?? rgbShown(state)
  const applyRgb = () => {
    setDraft(null)
    void onTarget(rgbBody(six, channels.map((c) => values[c])))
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
        <div class={block}>
          <RgbInputs
            label="Colour"
            values={values}
            channels={channels}
            disabled={disabled}
            change={(channel, value) => setDraft({ ...values, [channel]: value })}
          />
          <button class={compact ? 'btn sm' : 'btn'} disabled={disabled} onClick={applyRgb}>
            Set
          </button>
        </div>
      )}
    </>
  )
}
