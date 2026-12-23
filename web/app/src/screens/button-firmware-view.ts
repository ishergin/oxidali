import type {
  ButtonCandidate,
  ButtonFirmware,
  ButtonLink,
  ButtonUpdate,
  ButtonUpdateState,
} from '../api/types.js'
import { pad2 } from '../format.js'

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
  name: string
  version: string
  state: Tone
  selectable: boolean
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
  }
  return tones[state]
}

function choiceTone(candidate: ButtonCandidate, link: ButtonLink | null, offered: string | null): Tone {
  if (candidate.obstacle !== null) return OBSTACLES[candidate.obstacle] ?? { cls: 'idle', text: candidate.obstacle }
  if (link === 'not_answering') return NOT_ANSWERING
  return { cls: 'idle', text: offered === null ? 'no file' : `${offered} available` }
}

const RUNS_THE_NEW_ONE: ReadonlySet<ButtonUpdateState> = new Set(['trying', 'updated'])

export function firmwareRows(
  candidates: ButtonCandidate[],
  known: KnownButton[],
  offered: string | null,
  update: ButtonUpdate | null,
): FirmwareRow[] {
  return candidates.map((candidate) => {
    const short = candidate.short_address
    const button = known.find((one) => one.short === short)
    const part = update?.participants.find((one) => one.short_address === short)
    const from = part?.from_version ?? candidate.firmware_version ?? '—'
    const runsTheNew = part !== undefined && update !== null && RUNS_THE_NEW_ONE.has(part.state)
    const link = button?.link ?? null
    return {
      short,
      name: button?.name || `SA ${pad2(short)}`,
      version: runsTheNew ? update.version : part ? from : (candidate.firmware_version ?? '—'),
      state: part && update ? stateTone(part.state, update.version, from) : choiceTone(candidate, link, offered),
      selectable: offered !== null && candidate.obstacle === null && link !== 'not_answering',
    }
  })
}

export function isRunning({ phase }: ButtonUpdate): boolean {
  return phase === 'sending' || phase === 'trying'
}

export function shownUpdate(firmware: ButtonFirmware, left: string | null): ButtonUpdate | null {
  const { update } = firmware
  if (update === null || isRunning(update)) return update
  const dealtWith = update.operation_id === left || firmware.package?.version !== update.version
  return dealtWith ? null : update
}

export const buttonsText = (count: number) => (count === 1 ? '1 button' : `${count} buttons`)

export function timeLeft(seconds: number | null): string {
  return seconds === null || seconds < 60 ? 'Less than a minute left.' : `About ${Math.round(seconds / 60)} min left.`
}

const OUTCOMES: [ButtonUpdateState, string][] = [
  ['updated', 'updated'],
  ['went_back', 'went back'],
  ['no_answer', 'did not answer'],
  ['refused', 'refused the file'],
  ['incomplete', 'got only a part'],
  ['cancelled', 'cancelled'],
  ['interrupted', 'interrupted'],
]

export function outcomeTitle(update: ButtonUpdate): string {
  if (update.phase === 'cancelled') return `Update to ${update.version} cancelled`
  if (update.phase === 'interrupted') return `Update to ${update.version} interrupted`
  const counted = OUTCOMES.map(([state, text]) => ({
    count: update.participants.filter((one) => one.state === state).length,
    text,
  }))
  return counted.filter(({ count }) => count > 0).map(({ count, text }) => `${count} ${text}`).join(', ')
}

export function outcomeHint(update: ButtonUpdate, nameOf: (short: number) => string): string | null {
  if (update.phase === 'cancelled') return 'The buttons stay on the firmware they had.'
  if (update.phase === 'interrupted') {
    return 'This controller could not finish it. The buttons work as before; start again when it drives the bus.'
  }
  const back = update.participants.filter((one) => one.state === 'went_back')
  if (back.length === 0) return null
  const names = back.map((one) => nameOf(one.short_address)).join(', ')
  const versions = [...new Set(back.map((one) => one.from_version ?? '—'))].join(', ')
  return `${names} ${back.length === 1 ? 'works' : 'work'} as before, on ${versions}.`
}

export function retryable(update: ButtonUpdate): number[] {
  return update.participants.filter((one) => RETRIED.has(one.state)).map((one) => one.short_address)
}

const REFUSALS: Record<string, string> = {
  package_not_for_db4b: 'This file is for another device.',
  package_checksum: 'The file changed on its way to the controller. Send it again.',
  update_in_progress: 'An update is running. The file can be changed when it ends.',
  button_update_active: 'An update is already running.',
  commissioning_active: 'The bus is busy with commissioning. Try again when it ends.',
  discovery_active: 'The bus is being scanned. Try again when the scan ends.',
  too_late_to_cancel: 'The buttons already run the new firmware, so there is nothing left to cancel.',
  already_finished: 'The update has already ended.',
}

const DAMAGED = 'The file is damaged. Build or download it again.'
const DAMAGED_CAUSES = /^(package|image)_/

export function refusalText(failure: { code?: string; message?: string }): string {
  const cause = [failure.message, failure.code].find((one) => one !== undefined && one in REFUSALS)
  if (cause !== undefined) return REFUSALS[cause]
  if (failure.code !== undefined && DAMAGED_CAUSES.test(failure.code)) return DAMAGED
  return failure.message ?? 'The controller did not answer.'
}
