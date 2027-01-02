import type {
  ButtonCandidate,
  ButtonFirmware,
  ButtonLink,
  ButtonParticipant,
  ButtonUpdate,
  ButtonUpdateState,
  ChosenButton,
  Operation,
} from '../api/types.js'
import { notYetText } from '../components/loaded-view.js'
import { opFailure, pad2 } from '../format.js'

export const wholeState = ({ type, payload }: { type: string; payload: unknown }): ButtonFirmware | null =>
  type === 'ButtonFirmware' ? (payload as ButtonFirmware) : null

export interface Tone {
  cls: 'ok' | 'warn' | 'err' | 'run' | 'idle'
  text: string
}

export interface KnownButton {
  short: number
  name: string | null
  link: ButtonLink | null
}

export interface FirmwareRow {
  short: number
  serial: string
  name: string
  version: string
  state: Tone
  selectable: boolean
  older: boolean
}

const OBSTACLES: Record<string, Tone> = {
  up_to_date: { cls: 'ok', text: 'up to date' },
  another_product: { cls: 'idle', text: 'another product' },
  another_hardware: { cls: 'idle', text: 'another board' },
  another_firmware: { cls: 'idle', text: 'not from this version' },
  another_serial: { cls: 'idle', text: 'not for this button' },
  identity_unknown: { cls: 'warn', text: 'version not read' },
}

const NOT_ANSWERING: Tone = { cls: 'warn', text: 'not answering' }

const RETRIED: ReadonlySet<ButtonUpdateState> = new Set([
  'went_back',
  'no_answer',
  'incomplete',
  'cancelled',
  'interrupted',
  'not_started',
])

function stateTone(state: ButtonUpdateState, version: string, from: string): Tone {
  const tones: Record<ButtonUpdateState, Tone> = {
    waiting: { cls: 'idle', text: 'waiting' },
    receiving: { cls: 'run', text: 'receiving' },
    left_the_transfer: { cls: 'warn', text: 'started again' },
    not_answering: NOT_ANSWERING,
    restarting: { cls: 'run', text: 'restarting' },
    trying: { cls: 'warn', text: `trying ${version}` },
    updated: { cls: 'ok', text: 'updated' },
    went_back: { cls: 'err', text: `went back to ${from}` },
    no_answer: { cls: 'warn', text: 'did not answer' },
    refused: { cls: 'err', text: 'refused the file' },
    incomplete: { cls: 'err', text: 'not all of it arrived' },
    cancelled: { cls: 'idle', text: `stays on ${from}` },
    interrupted: { cls: 'warn', text: 'interrupted' },
    verdict_unknown: { cls: 'warn', text: `${version} not confirmed` },
    replaced: { cls: 'warn', text: 'another button here' },
    up_to_date: { cls: 'ok', text: `already on ${version}` },
    not_started: { cls: 'err', text: `did not start ${version}` },
  }
  return tones[state]
}

function choiceTone(candidate: ButtonCandidate, link: ButtonLink | null, offered: string | null): Tone {
  if (candidate.obstacle !== null) return OBSTACLES[candidate.obstacle] ?? { cls: 'idle', text: candidate.obstacle }
  if (link === 'not_answering') return NOT_ANSWERING
  if (isOlder(offered, candidate.firmware_version)) return { cls: 'warn', text: `${offered} is older` }
  return { cls: 'idle', text: offered === null ? 'no file' : `${offered} available` }
}

function isOlder(offered: string | null, runs: string | null): boolean {
  if (offered === null || runs === null) return false
  const [major, minor] = offered.split('.').map(Number)
  const [ownMajor, ownMinor] = runs.split('.').map(Number)
  return major < ownMajor || (major === ownMajor && minor < ownMinor)
}

const RUNS_THE_NEW_ONE: ReadonlySet<ButtonUpdateState> = new Set(['trying', 'updated', 'verdict_unknown', 'up_to_date'])

function partOf(candidate: ButtonCandidate, update: ButtonUpdate | null): ButtonParticipant | undefined {
  const part = update?.participants.find((one) => one.short_address === candidate.short_address)
  return part !== undefined && (candidate.in_update || part.state === 'replaced') ? part : undefined
}

export function firmwareRows(
  candidates: ButtonCandidate[],
  known: KnownButton[],
  offered: string | null,
  update: ButtonUpdate | null,
): FirmwareRow[] {
  return candidates.map((candidate) => {
    const short = candidate.short_address
    const button = known.find((one) => one.short === short)
    const part = partOf(candidate, update)
    const from = part?.from_version ?? candidate.firmware_version ?? '—'
    const runsTheNew = part !== undefined && update !== null && RUNS_THE_NEW_ONE.has(part.state)
    const link = button?.link ?? null
    return {
      short,
      serial: candidate.serial,
      name: button?.name || `SA ${pad2(short)}`,
      version: runsTheNew ? update.version : part ? from : (candidate.firmware_version ?? '—'),
      state: part && update ? stateTone(part.state, update.version, from) : choiceTone(candidate, link, offered),
      selectable: offered !== null && candidate.obstacle === null && link !== 'not_answering',
      older: isOlder(offered, candidate.firmware_version),
    }
  })
}

export function firstChoice(rows: FirmwareRow[]): ReadonlySet<string> {
  return new Set(rows.filter((row) => row.selectable && !row.older).map((row) => row.serial))
}

export function chosenButtons(rows: FirmwareRow[], picked: ReadonlySet<string>): ChosenButton[] {
  const chosen = rows.filter((row) => row.selectable && picked.has(row.serial))
  return chosen.map(({ short, serial }) => ({ short_address: short, serial }))
}

export function isRunning({ phase }: ButtonUpdate): boolean {
  return phase === 'sending' || phase === 'trying'
}

export function shownUpdate(firmware: ButtonFirmware, left: string | null): ButtonUpdate | null {
  const { update } = firmware
  if (update === null || isRunning(update)) return update
  const replaced = firmware.package !== null && firmware.package.version !== update.version
  const dealtWith = update.operation_id === left || replaced
  return dealtWith ? null : update
}

export const buttonsText = (count: number) => (count === 1 ? '1 button' : `${count} buttons`)

const AS_USUAL = 'The buttons and the light work as usual.'

function timeLeft(seconds: number): string {
  return seconds < 60 ? 'Less than a minute left.' : `About ${Math.round(seconds / 60)} min left.`
}

type NameOf = (short: number) => string

const AT_WORK: ReadonlySet<ButtonUpdateState> = new Set(['waiting', 'receiving', 'left_the_transfer', 'restarting'])

export function sendingText(update: ButtonUpdate, nameOf: NameOf): { title: string; hint: string } {
  const away = inStates(update, new Set(['not_answering']))
  if (away.length > 0 && inStates(update, AT_WORK).length === 0) {
    const title = `Waiting for ${away.map((one) => nameOf(one.short_address)).join(', ')}`
    return { title, hint: `It is updated if it answers within 30 min. ${AS_USUAL}` }
  }
  const left = update.seconds_left === null ? '' : `${timeLeft(update.seconds_left)} `
  return { title: `Sending ${update.version}`, hint: `${left}${AS_USUAL}` }
}

function inStates(update: ButtonUpdate, states: ReadonlySet<ButtonUpdateState>): ButtonParticipant[] {
  return update.participants.filter((one) => states.has(one.state))
}

const OUTCOMES: [ButtonUpdateState, string][] = [
  ['updated', 'updated'],
  ['went_back', 'went back'],
  ['no_answer', 'did not answer'],
  ['refused', 'refused the file'],
  ['incomplete', 'got only a part'],
  ['cancelled', 'cancelled'],
  ['interrupted', 'interrupted'],
  ['verdict_unknown', 'not confirmed'],
  ['not_started', 'did not start it'],
  ['up_to_date', 'already up to date'],
  ['replaced', 'replaced by another button'],
]

export function outcomeTitle(update: ButtonUpdate): string {
  const counted = OUTCOMES.map(([state, text]) => ({ count: inStates(update, new Set([state])).length, text }))
  const met = counted.filter(({ count }) => count > 0)
  if (met.length === 1 && met[0].text === update.phase) return `Update to ${update.version} ${update.phase}`
  return met.map(({ count, text }) => `${count} ${text}`).join(', ')
}

const ON_THE_OLD_ONE: ReadonlySet<ButtonUpdateState> = new Set([
  'went_back',
  'refused',
  'incomplete',
  'cancelled',
  'interrupted',
  'not_started',
])

function asBefore(update: ButtonUpdate, nameOf: NameOf): string {
  const old = inStates(update, ON_THE_OLD_ONE)
  if (old.length === 0) return ''
  if (old.length === update.participants.length) return 'The buttons stay on the firmware they had.'
  const versions = [...new Set(old.map((one) => one.from_version ?? '—'))].join(', ')
  return `${namesOf(old, nameOf)} ${old.length === 1 ? 'works' : 'work'} as before, on ${versions}.`
}

function namesOf(participants: ButtonParticipant[], nameOf: NameOf): string {
  return participants.map((one) => nameOf(one.short_address)).join(', ')
}

function notConfirmed(update: ButtonUpdate, nameOf: NameOf): string {
  const open = inStates(update, new Set(['verdict_unknown']))
  if (open.length === 0) return ''
  const [runs, stays] = open.length === 1 ? ['runs', 'it stays'] : ['run', 'they stay']
  return `${namesOf(open, nameOf)} ${runs} ${update.version}, but whether ${stays} was not read. Scan the input devices later.`
}

function leftAlone(update: ButtonUpdate): string {
  const places = inStates(update, new Set(['replaced'])).map((one) => `SA ${pad2(one.short_address)}`)
  if (places.length === 0) return ''
  return `At ${places.join(', ')} there is another button now, and nothing was sent to it. Scan the input devices.`
}

export function outcomeHint(update: ButtonUpdate, nameOf: NameOf, offered: string | null): string | null {
  const stopped = update.phase === 'interrupted' ? 'This controller could not finish it.' : ''
  const next = offered === null ? REFUSALS.no_package : 'Start again when it drives the bus.'
  const again = inStates(update, new Set(['interrupted'])).length > 0 ? next : ''
  const told = [stopped, asBefore(update, nameOf), notConfirmed(update, nameOf), leftAlone(update), again].filter((one) => one !== '')
  return told.length === 0 ? null : told.join(' ')
}

export function retryable(update: ButtonUpdate, candidates: ButtonCandidate[], offered: string | null): ChosenButton[] {
  const missed = inStates(update, RETRIED).map((one) => one.short_address)
  const fits = (one: ButtonCandidate) => one.in_update && one.obstacle === null && missed.includes(one.short_address)
  return offered === null ? [] : candidates.filter(fits).map(({ short_address, serial }) => ({ short_address, serial }))
}

export function emptyText(candidates: ButtonCandidate[] | null, error: string | null): string | null {
  if (candidates === null) return notYetText('the buttons', error)
  return candidates.length === 0 ? 'No DB4B button is known. Scan the input devices first.' : null
}

const SEND_AGAIN = 'Not all of the file arrived. Send it again.'

const REFUSALS: Record<string, string> = {
  package_not_for_db4b: 'This file is for another device.',
  image_for_service: 'This is a service file. It goes in with a programmer, not over the bus.',
  package_checksum: 'The file changed on its way to the controller. Send it again.',
  update_in_progress: 'An update is running. The file can be changed when it ends.',
  button_update_active: 'An update is already running.',
  commissioning_active: 'The bus is busy with commissioning. Try again when it ends.',
  discovery_active: 'The bus is being scanned. Try again when the scan ends.',
  too_late_to_cancel: 'The buttons already run the new firmware, so there is nothing left to cancel.',
  already_finished: 'The update has already ended.',
  no_such_update: 'The update has already ended.',
  no_such_part: 'The file is too large for a button.',
  part_length: SEND_AGAIN,
  parts_missing: SEND_AGAIN,
  package_changed: 'The file on the controller is another one now. Look at the list and start again.',
  button_replaced: 'Another button is at one of these addresses now. Look at the list and start again.',
  no_package: 'The controller has no file. Choose it again.',
  button_not_found: 'The button is no longer known. Scan the input devices.',
  up_to_date: 'already runs this version.',
  another_product: 'is another product.',
  another_hardware: 'has a board this file is not for.',
  another_firmware: 'runs a version this file does not update.',
  another_serial: 'is not a button this file is for.',
  identity_unknown: 'did not tell its version. Scan the input devices.',
}

const ONE_BUTTON = /^button (\d+)$/
const BARE_CODE = /^[a-z0-9_]+$/

const DAMAGED = 'The file is damaged. Build or download it again.'
const DAMAGED_CAUSES = /^(package|image)_/

interface Failure {
  code?: string
  message?: string
}

const knownCause = ({ code, message }: Failure) => [message, code].find((one) => one !== undefined && one in REFUSALS)

export function notKeptText(kept: Pick<Operation, 'status' | 'error'>): string {
  if (kept.error && knownCause(kept.error)) return refusalText(kept.error)
  const why = opFailure(kept)
  return why ? `The controller could not keep the file: ${why}` : 'The controller could not keep the file. Try again.'
}

export function refusalText(failure: Failure): string {
  const cause = knownCause(failure)
  if (cause !== undefined && cause in OBSTACLES) {
    const [, short] = ONE_BUTTON.exec(failure.message ?? '') ?? []
    return `${short === undefined ? 'The button' : `SA ${pad2(Number(short))}`} ${REFUSALS[cause]}`
  }
  if (cause !== undefined) return REFUSALS[cause]
  if (failure.code !== undefined && DAMAGED_CAUSES.test(failure.code)) return DAMAGED
  if (failure.message === undefined) return 'The controller did not answer.'
  return BARE_CODE.test(failure.message) ? `The controller refused it: ${failure.message.replaceAll('_', ' ')}.` : failure.message
}
