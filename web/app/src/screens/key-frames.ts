import type { ButtonStep } from '../api/types.js'

const HEX = 16
const DIGITS_PER_BYTE = 2
const BYTES: Record<string, number> = { raw16: 2, raw24: 3 }

const FIRST_SPECIAL = 0xa0
const LAST_SPECIAL = 0xfb
const GEAR_ADDRESSING = [0xa5, 0xa7, 0xb7]
const GEAR_SET_SHORT_ADDRESS = 0x80
const FIRST_GEAR_SETTING = 0x20
const LAST_GEAR_SETTING = 0x81

const DEVICE_SPECIAL = 0xc1
const DEVICE_ADDRESSING = [0x01, 0x02, 0x08]
const DEVICE_ITSELF = 0xfe
const DEVICE_FORBIDDEN = [0x14, 0x1d]
const FIRST_DEVICE_QUERY = 0x30
const FIRST_INSTANCE_SETTING = 0x61
const LAST_INSTANCE_SETTING = 0x68
const LAST_BUTTON_TIMER = 0x03

export const RAW_CHOICES: readonly [string, readonly (readonly [string, string])[]] = [
  'Raw frame',
  [['raw16', '16-bit frame'], ['raw24', '24-bit frame']],
]

export const isRaw = (command: string) => command in BYTES

function bytesOf({ command, frame }: ButtonStep): number[] | null {
  const text = frame ?? ''
  if (!/^[0-9a-f]*$/i.test(text) || text.length !== BYTES[command] * DIGITS_PER_BYTE) return null
  return Array.from({ length: BYTES[command] }, (_, at) => Number.parseInt(text.slice(at * DIGITS_PER_BYTE, (at + 1) * DIGITS_PER_BYTE), HEX))
}

const isCommand = (address: number) => (address & 1) === 1
const isSpecial = (address: number) => address >= FIRST_SPECIAL && address <= LAST_SPECIAL
const within = (value: number, first: number, last: number) => value >= first && value <= last

function endangersTheGear([address, opcode]: number[]): boolean {
  if (isSpecial(address)) return GEAR_ADDRESSING.includes(address)
  return isCommand(address) && opcode === GEAR_SET_SHORT_ADDRESS
}

function endangersTheDevices([address, instance, opcode]: number[]): boolean {
  if (address === DEVICE_SPECIAL) return DEVICE_ADDRESSING.includes(instance)
  return isCommand(address) && instance === DEVICE_ITSELF && DEVICE_FORBIDDEN.includes(opcode)
}

function setsTheDevices([address, instance, opcode]: number[]): boolean {
  if (!isCommand(address) || address === DEVICE_SPECIAL) return false
  if (instance === DEVICE_ITSELF) return opcode < FIRST_DEVICE_QUERY
  return opcode <= LAST_BUTTON_TIMER || within(opcode, FIRST_INSTANCE_SETTING, LAST_INSTANCE_SETTING)
}

export function changesSettings(step: ButtonStep): boolean {
  const bytes = bytesOf(step)
  if (bytes === null) return false
  if (step.command === 'raw24') return setsTheDevices(bytes)
  const [address, opcode] = bytes
  return isCommand(address) && !isSpecial(address) && within(opcode, FIRST_GEAR_SETTING, LAST_GEAR_SETTING)
}

export function frameProblem(step: ButtonStep): string | null {
  const bytes = bytesOf(step)
  if (bytes === null) return `A ${step.command === 'raw16' ? '16' : '24'}-bit frame is ${BYTES[step.command] * DIGITS_PER_BYTE} hex digits.`
  const endangers = step.command === 'raw16' ? endangersTheGear(bytes) : endangersTheDevices(bytes)
  return endangers ? 'This frame could take addresses away or silence the whole bus, so the button does not take it.' : null
}

export function withFrame(step: ButtonStep, typed: string): ButtonStep {
  const next = { ...step, frame: typed.replace(/\s/g, '').toUpperCase() }
  const chosen = !changesSettings(step) && (step.twice ?? false)
  return { ...next, twice: changesSettings(next) || chosen }
}
