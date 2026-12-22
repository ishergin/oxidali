import type { InputButton } from '../api/types'
import { Chip } from '../components/ui'
import { pauseText } from './button-view'
import { inputLink, type LinkFields } from './input-link'

const STATES = {
  present: { cls: 'ok', text: 'present' },
  not_answering: { cls: 'warn', text: 'not answering' },
  paused: { cls: 'idle', text: 'not asked' },
  unknown: { cls: 'idle', text: 'not asked yet' },
  not_seen: { cls: 'idle', text: 'not seen' },
} as const

const NOT_SEEN = 'No answer and no event since the last scan began or this controller started. Only a scan asks this device.'

export function InputState({ device, button }: { device: LinkFields; button: InputButton | undefined }) {
  const link = inputLink(device)
  const { cls, text } = STATES[link] ?? STATES.unknown
  const cause = link === 'paused' ? pauseText(button) : null
  return (
    <>
      <Chip cls={cls} title={link === 'not_seen' ? NOT_SEEN : undefined}>{text}</Chip>
      {cause && <span class="note">{cause}</span>}
    </>
  )
}
