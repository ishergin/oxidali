import type { InputButton, InputDeviceSummary } from '../api/types.js'
import { pad2 } from '../format.js'

export type PlaceChange = 'replace' | 'reset'

type Row = Pick<InputDeviceSummary, 'short_address' | 'name'>

const NOT_KNOWN_YET = 'Which button is here is not known yet'

export function replaceBlock(button: InputButton | undefined, settingsRead: boolean): string | null {
  if (button === undefined) return NOT_KNOWN_YET
  if (button.presence.link === 'present') return 'This button still answers'
  return settingsRead ? null : 'Its settings were never read, so there is nothing to carry over'
}

export function resetBlock(button: InputButton | undefined): string | null {
  if (button === undefined) return NOT_KNOWN_YET
  return button.presence.link === 'not_answering' ? 'This button does not answer' : null
}

export function newcomerText(row: Row): string {
  return `SA ${pad2(row.short_address)}${row.name ? ` · ${row.name}` : ''}`
}

export function newcomerCost(row: Row): string {
  const own = row.name ? `“${row.name}” ` : ''
  return `The button ${own}at SA ${pad2(row.short_address)} gets the settings and the address of the burnt one. What it was set to do itself is lost, and SA ${pad2(row.short_address)} becomes free.`
}
