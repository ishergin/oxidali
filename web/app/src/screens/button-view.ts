import type { ButtonPause, ButtonPortMode, InputButton, InputDeviceSummary } from '../api/types.js'
import { OWN_DEVICE_TYPES } from './cluster-inputs-view.js'

export const BUTTON_TYPES: ReadonlySet<string> = new Set([
  ...OWN_DEVICE_TYPES,
  'ButtonPresenceChangedEvent',
  'DropNotice',
])

const PORT_MODES: Record<ButtonPortMode, string> = {
  four_keys: '4 keys',
  encoder_and_two_keys: 'Knob + 2 keys',
  encoder_with_push_and_key: 'Knob with push + key',
}

export const PORT_MODE_CHOICES = Object.entries(PORT_MODES) as [ButtonPortMode, string][]

export function hasKnob(mode: ButtonPortMode | null): boolean {
  return mode !== null && mode !== 'four_keys'
}

const PAUSES: Record<ButtonPause, string> = {
  standby: 'standby controller',
  quiescent_mode: 'quiescent mode',
  adapter_disabled: 'the adapter is off',
  bus_job: 'scan or update running',
}

const SERIAL_BYTE = /.{2}/g

type Row = Pick<InputDeviceSummary, 'short_address' | 'product'>

export function buttonAddresses(rows: Row[]): number[] {
  return rows.filter((row) => row.product === 'db4b').map((row) => row.short_address)
}

export function portModeText(mode: ButtonPortMode | null): string | null {
  return mode === null ? null : PORT_MODES[mode]
}

export function buttonNote(button: InputButton): string | null {
  const known = [portModeText(button.port_mode), button.identity.firmware].filter((part) => part !== null)
  return known.length > 0 ? known.join(' · ') : null
}

export function serialText(serial: string): string {
  return (serial.match(SERIAL_BYTE) ?? []).join(' ')
}

export function pauseText(button: InputButton | undefined): string | null {
  const cause = button?.presence.paused_by ?? null
  return cause === null ? null : PAUSES[cause]
}
