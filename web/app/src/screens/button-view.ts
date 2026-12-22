import type { ButtonPortMode, InputButton, InputDeviceSummary } from '../api/types.js'

const PORT_MODES: Record<ButtonPortMode, string> = {
  four_keys: '4 keys',
  encoder_and_two_keys: 'Knob + 2 keys',
  encoder_with_push_and_key: 'Knob with push + key',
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

export function serialText(serial: string | null): string | null {
  return serial === null ? null : (serial.match(SERIAL_BYTE) ?? []).join(' ')
}
