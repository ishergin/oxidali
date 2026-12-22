import type { ButtonLink, InputDeviceSummary } from '../api/types.js'

export type LinkFields = Pick<InputDeviceSummary, 'link' | 'present'>

export type InputLink = ButtonLink | 'not_seen'

export function inputLink(device: LinkFields): InputLink {
  return device.link ?? (device.present ? 'present' : 'not_seen')
}

export function silentInputs(devices: LinkFields[]): string {
  const counted = (link: InputLink) => devices.filter((device) => inputLink(device) === link).length
  const parts = [
    { count: counted('not_answering'), text: 'not answering' },
    { count: counted('not_seen'), text: 'not seen' },
  ]
  return parts.filter(({ count }) => count > 0).map(({ count, text }) => ` · ${count} ${text}`).join('')
}
