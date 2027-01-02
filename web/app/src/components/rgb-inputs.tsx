import { BYTES, typedNumber } from '../typed'
import { NumberText } from './number-text'

export type RgbwafChannel = 'r' | 'g' | 'b' | 'w' | 'a' | 'f'

const THREE: readonly RgbwafChannel[] = ['r', 'g', 'b']

export function RgbInputs({
  label,
  values,
  channels = THREE,
  dirty,
  disabled,
  change,
}: {
  label: string
  values: Partial<Record<RgbwafChannel, number>>
  channels?: readonly RgbwafChannel[]
  dirty?: boolean
  disabled?: boolean
  change: (channel: RgbwafChannel, value: number) => void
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
          change={(value) => change(channel, value)}
        />
      ))}
    </span>
  )
}
