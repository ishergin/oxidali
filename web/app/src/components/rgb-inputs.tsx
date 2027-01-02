import { BYTES, type Typed, typedNumber } from '../typed'
import { RGB_CHANNELS, type RgbwafChannel } from './colour-draft'
import { NumberText } from './number-text'

export function RgbInputs({
  label,
  values,
  channels = RGB_CHANNELS,
  dirty,
  disabled,
  change,
  typed,
}: {
  label: string
  values: Partial<Record<RgbwafChannel, number>>
  channels?: readonly RgbwafChannel[]
  dirty?: boolean
  disabled?: boolean
  change?: (channel: RgbwafChannel, value: number) => void
  typed?: (channel: RgbwafChannel, typed: Typed<number> | null) => void
}) {
  const { r = 0, g = 0, b = 0 } = values
  return (
    <span class="channels">
      <span class="swatch" style={`background:rgb(${r},${g},${b})`} />
      {channels.map((channel) => (
        <NumberText
          key={channel}
          label={`${label}, ${channel.toUpperCase()}`}
          value={values[channel] ?? 0}
          read={(raw) => typedNumber(raw, BYTES)}
          dirty={dirty}
          disabled={disabled}
          change={(value) => change?.(channel, value)}
          heard={(now) => typed?.(channel, now)}
        />
      ))}
    </span>
  )
}
