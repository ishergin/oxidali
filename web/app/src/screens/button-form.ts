import type { ButtonMode, ButtonRecord, ButtonSettings, InputInstance, RuleJson } from '../api/types.js'
import { hasKnob, portModeText } from './button-view.js'
import { fieldPatch, unsavedLineOf, withFieldEdit } from './field-edits.js'

export type ButtonFields = Pick<ButtonRecord, 'port_mode' | 'indicators_fitted' | 'encoder_reversed'>

export interface HeldSettings {
  generation: number
  settings: ButtonRecord
}

export interface ButtonDraft {
  generation: number
  edits: Partial<ButtonFields>
}

export interface ButtonSettingsBody {
  base_generation: number
  settings: ButtonRecord
  mode?: ButtonMode
}

const LABELS: readonly (readonly [keyof ButtonFields, string])[] = [
  ['port_mode', 'Connected'],
  ['encoder_reversed', 'Turning right'],
  ['indicators_fitted', 'Indicator LEDs'],
]

export function heldSettings(read: ButtonSettings | null): HeldSettings | null {
  if (!read || read.settings === null || read.generation === null) return null
  return { generation: read.generation, settings: read.settings }
}

export function editButton(held: HeldSettings, draft: ButtonDraft | null, change: Partial<ButtonFields>): ButtonDraft | null {
  const edits = withFieldEdit<ButtonFields>(draft?.edits ?? {}, change, held.settings)
  return edits && { generation: draft?.generation ?? held.generation, edits }
}

export function pendingDraft(held: HeldSettings, draft: ButtonDraft | null): ButtonDraft | null {
  const edits = draft ? fieldPatch<ButtonFields>(draft.edits, held.settings) : {}
  return draft && Object.keys(edits).length > 0 ? { ...draft, edits } : null
}

export function changedOnTheButton(held: HeldSettings, draft: ButtonDraft | null): boolean {
  return draft !== null && draft.generation !== held.generation
}

export function overTheNewSettings(held: HeldSettings, draft: ButtonDraft): ButtonDraft {
  return { ...draft, generation: held.generation }
}

export function recordOf(held: HeldSettings, draft: ButtonDraft | null): ButtonRecord {
  const actions = draft?.edits.port_mode === undefined ? held.settings.actions : []
  return { ...held.settings, ...draft?.edits, actions }
}

export function asksForAMode(read: ButtonSettings, draft: ButtonDraft): boolean {
  const mayActItself = read.mode === null && read.settings?.controllers_group === null && read.settings.actions.length > 0
  return draft.edits.port_mode !== undefined && (read.mode === 'autonomous' || mayActItself)
}

export function bodyOf(held: HeldSettings, draft: ButtonDraft, mode: ButtonMode | null = null): ButtonSettingsBody {
  const body = { base_generation: draft.generation, settings: recordOf(held, draft) }
  return mode === null ? body : { ...body, mode }
}

export function unsavedButtonLine(draft: ButtonDraft): string {
  return unsavedLineOf(LABELS, draft.edits)
}

export function recordText(record: ButtonRecord): string {
  const count = record.actions.length
  const parts = [
    portModeText(record.port_mode) ?? 'an unknown port mode',
    hasKnob(record.port_mode) ? `turning right: ${record.encoder_reversed ? 'less' : 'more'}` : null,
    `LEDs ${record.indicators_fitted ? 'on' : 'off'}`,
    `${count === 0 ? 'no' : count} key ${count === 1 ? 'action' : 'actions'}`,
  ]
  return parts.filter((part) => part !== null).join(', ')
}

export function owesEvents(cutShort: boolean, instances: readonly Pick<InputInstance, 'event_scheme_confirmed'>[]): boolean {
  return cutShort && instances.some((instance) => !instance.event_scheme_confirmed)
}

interface KeyTrigger {
  kind?: string
  device_short_address?: number
  instance_number?: number
  adapter_id?: number
}

export function rulesOnKeys(rules: readonly RuleJson[], adapter: number, short: number): string[] {
  const onKey = (trigger: unknown) => {
    const { kind, device_short_address, instance_number, adapter_id } = trigger as KeyTrigger
    const ours = kind?.startsWith('input_') && adapter_id === adapter && device_short_address === short
    return ours && instance_number !== undefined
  }
  return rules.filter((rule) => rule.enabled && rule.triggers.some(onKey)).map((rule) => rule.name)
}

export function knobParts(held: ButtonRecord, wanted: ButtonRecord): string | null {
  if (hasKnob(held.port_mode) || !hasKnob(wanted.port_mode)) return null
  return 'A knob needs 10 nF at C26 and C27 of the board. A board made for keys has 100 nF there, and a quick turn loses steps with them.'
}

const CLEARS = 'Clears the actions, timers and event filters of all keys.'

export function portChangeCost(rules: readonly string[] | null): string {
  if (rules === null) return `${CLEARS} Rules of its keys are switched off until you look at them.`
  if (rules.length === 0) return CLEARS
  const names = rules.map((name) => `«${name}»`).join(', ')
  return rules.length === 1
    ? `${CLEARS} Rule ${names} would start from another key, so it is switched off until you look at it.`
    : `${CLEARS} Rules ${names} would start from another key, so they are switched off until you look at them.`
}
