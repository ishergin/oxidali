import { useState } from 'preact/hooks'
import type { CapabilityFlags, ColorTemperatureRange, RuntimeState, TargetStateRequest } from '../api/types'
import { notify } from '../toast'
import { CctSlider, RgbInputs, type RgbwafChannel } from './ui'

const CHANNEL_MAX = 255
const SIX: readonly RgbwafChannel[] = ['r', 'g', 'b', 'w', 'a', 'f']
const THREE: readonly RgbwafChannel[] = ['r', 'g', 'b']

function rgbShown(state: RuntimeState): Record<RgbwafChannel, string> {
  const { rgb, waf } = state
  return {
    r: String(rgb?.r ?? 0),
    g: String(rgb?.g ?? 0),
    b: String(rgb?.b ?? 0),
    w: String(waf?.w ?? 0),
    a: String(waf?.a ?? 0),
    f: String(waf?.f ?? 0),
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
  const [draft, setDraft] = useState<Record<RgbwafChannel, string> | null>(null)
  const six = capabilities.rgbwaf
  const channels = six ? SIX : THREE
  const values = draft ?? rgbShown(state)
  const applyRgb = () => {
    const numbers = channels.map((c) => Number(values[c]))
    if (numbers.some((v) => !Number.isFinite(v) || v < 0 || v > CHANNEL_MAX)) {
      notify('Set RGB', 'failed', 'components must be 0–255')
      return
    }
    setDraft(null)
    void onTarget(rgbBody(six, numbers))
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
            values={values}
            channels={channels}
            compact={compact}
            disabled={disabled}
            onInput={(c, raw) => setDraft({ ...values, [c]: raw })}
          />
          <button class={compact ? 'btn sm' : 'btn'} disabled={disabled} onClick={applyRgb}>
            Set
          </button>
        </div>
      )}
    </>
  )
}
