import type { ButtonMode, ButtonPause, ButtonPortMode, ButtonSettings, InputButton, InputDeviceSummary } from '../api/types.js'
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

export const MODE_CHOICES: readonly (readonly [ButtonMode, string])[] = [
  ['events_only', 'Only sends events'],
  ['spare', 'Acts when no controller answers'],
  ['autonomous', 'Always acts itself'],
]

export const MODES_WITHOUT_COMMANDS = MODE_CHOICES.filter(([mode]) => mode !== 'autonomous')

export function modeAfterwards(mode: ButtonMode | null): string {
  return mode === null
    ? 'It always acts itself, and this leaves it no command to send. Choose what it does then.'
    : MODE_WORK[mode]
}

const MODE_WORK: Record<ButtonMode, string> = {
  events_only: 'At a press it sends an event and does nothing more. The controller does the rest; without it a press does nothing.',
  spare:
    'After the event the button asks whether a controller is running. An answer: it does nothing more. Silence, twice: it does the action itself.',
  autonomous:
    'At a press it sends its own commands and no event, with the controller and without it. So a press does not find this button: a scan and Identify do.',
}

export function modeWork(mode: ButtonMode | null): string {
  return mode === null ? 'The button has not said yet how it works.' : MODE_WORK[mode]
}

export function modeBlock(mode: ButtonMode, held: ButtonSettings): string | null {
  const alone = mode === 'autonomous' && held.settings?.actions.length === 0
  return alone ? 'No key has a command of its own yet: give a key one on Keys first' : null
}

const MODE_COST: Record<ButtonMode, string> = {
  events_only: 'Without the controller the keys do nothing. What they did themselves stays in the button for another mode.',
  spare: 'The button sends its events again, and the controller acts on them. A key the controller has no action for takes the one from the button; what it cannot take is marked on Keys.',
  autonomous: "The controller's actions on these keys, and rules started by them, will not run in this mode.",
}

export function modeCost(mode: ButtonMode, less: readonly string[]): string {
  const keys = mode === 'autonomous' && less.length > 0 ? ` These do less than before: ${less.join(', ')}.` : ''
  return `${MODE_COST[mode]}${keys}`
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
