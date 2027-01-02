import type { ButtonDeed, ButtonStep, ButtonTarget } from '../api/types.js'
import { LEVEL_MAX } from '../format.js'

const BIT_MS = 1 / 1.2
const START_BITS = 1
const BITS_PER_BYTE = 8
const AFTER_A_FRAME_MS = 14.15
const BETWEEN_COMMANDS_MS = 15.2
const AFTER_AN_ANSWER_MS = 28.5
const AFTER_THE_CONTROLLERS_MS = 17.7
const PAUSE_IS_NOTICED_MS = 6

const EVERYONE = 0xfe
const COMMAND = 1
const FIRST_GROUP = 0x40
const DEVICE_ITSELF = 0xfe
const QUERY_APPLICATION_CONTROLLER = 0x3d
const QUERY_PRESENT = 0x91
const QUERY_POWER_ON = 0x93
const QUERY_LEVEL = 0xa0
const STOP_FADING = 0xff
const GO_TO_SCENE = 0x10
const [DTR0, DTR1, DTR2] = [0xa3, 0xc3, 0xc5]
const DEVICE_TYPE_8 = [0xc1, 0x08]
const [ACTIVATE, SET_TEMPERATURE, COOLER, WARMER, SET_RGB, SET_WAF] = [0xe2, 0xe7, 0xe8, 0xe9, 0xeb, 0xec]
const OPCODES: Record<string, number> = {
  off: 0x00, up: 0x01, down: 0x02, step_up: 0x03, step_down: 0x04, max: 0x05, min: 0x06,
  step_down_and_off: 0x07, on_and_step_up: 0x08, last_active: 0x0a,
}
const FIRST_HUES: Record<string, [number, number, number]> = { hue_forward: [254, 64, 0], hue_back: [254, 0, 62] }
const COLOURS = ['temperature', 'colour', 'hue_forward', 'hue_back']

const SRGB_KNEE = 0.04045
const CHANNEL_MAX = 0xff

type Frame = readonly number[]

export interface Sent {
  frames: string[]
  ms: number
}

function addressOf(target: ButtonTarget | undefined): number {
  if (target === undefined || target.scope === 'broadcast') return EVERYONE
  return ((target.scope === 'group' ? FIRST_GROUP : 0) | (target.address ?? 0)) << 1
}

const command = (step: ButtonStep, opcode: number): Frame => [addressOf(step.target) | COMMAND, opcode]
const level = (step: ButtonStep, value: number): Frame => [addressOf(step.target), value]
const sameLamps = (one: ButtonStep, other: ButtonStep | undefined) => other !== undefined && addressOf(one.target) === addressOf(other.target)

export function channelLevel(srgb: number): number {
  const code = srgb / CHANNEL_MAX
  const light = code <= SRGB_KNEE ? code / 12.92 : ((code + 0.055) / 1.055) ** 2.4
  return srgb === 0 ? 0 : Math.max(Math.round(light * LEVEL_MAX), 1)
}

function stagedColour(step: ButtonStep): Frame[] {
  if (step.command === 'temperature') {
    const mirek = step.mirek ?? 0
    return [[DTR0, mirek & 0xff], [DTR1, mirek >> BITS_PER_BYTE], DEVICE_TYPE_8, command(step, SET_TEMPERATURE)]
  }
  const [red, green, blue] = step.rgb?.map(channelLevel) ?? FIRST_HUES[step.command]
  const staged = [[DTR0, red], [DTR1, green], [DTR2, blue], DEVICE_TYPE_8, command(step, SET_RGB)]
  return [...staged, [DTR0, 0], [DTR1, 0], [DTR2, 0], DEVICE_TYPE_8, command(step, SET_WAF)]
}

const activated = (step: ButtonStep): Frame[] => [DEVICE_TYPE_8, command(step, ACTIVATE)]

function raw({ frame = '', twice }: ButtonStep): Frame[] {
  const bytes = [...frame.matchAll(/../g)].map(([byte]) => Number.parseInt(byte, 16))
  return twice ? [bytes, bytes] : [bytes]
}

function plain(step: ButtonStep, lit: boolean): Frame[] {
  switch (step.command) {
    case 'level':
      return [level(step, step.level ?? 0)]
    case 'stop_fading':
      return [level(step, STOP_FADING)]
    case 'scene':
      return [command(step, GO_TO_SCENE + (step.scene ?? 0))]
    case 'dim_alternate':
      return [command(step, lit ? OPCODES.up : OPCODES.on_and_step_up)]
    case 'cooler':
    case 'warmer':
      return [DEVICE_TYPE_8, command(step, step.command === 'cooler' ? COOLER : WARMER)]
    case 'raw16':
    case 'raw24':
      return raw(step)
    default:
      return step.command in OPCODES ? [command(step, OPCODES[step.command])] : []
  }
}

function unit(step: ButtonStep, next: ButtonStep | undefined, lit: boolean): { frames: Frame[]; steps: number } {
  const both = next !== undefined && sameLamps(step, next)
  if (COLOURS.includes(step.command)) {
    const follows = both && next.command === 'level'
    return { frames: [...stagedColour(step), ...(follows ? plain(next, lit) : activated(step))], steps: follows ? 2 : 1 }
  }
  if (both && COLOURS.includes(next.command)) {
    if (step.command === 'level') return { frames: [...stagedColour(next), ...plain(step, lit)], steps: 2 }
    if (step.command === 'last_active') return { frames: [...stagedColour(next), ...activated(next), ...plain(step, lit)], steps: 2 }
  }
  return { frames: plain(step, lit), steps: 1 }
}

class Line {
  readonly sent: Sent = { frames: [], ms: 0 }
  private gap = 0

  say(frame: Frame, gap: number) {
    this.sent.frames.push(frame.map((byte) => byte.toString(16).toUpperCase().padStart(2, '0')).join(' '))
    this.sent.ms += this.gap + (frame.length * BITS_PER_BYTE + START_BITS) * BIT_MS
    this.gap = gap
  }

  wait(pause: number) {
    if (this.sent.frames.length > 0) this.gap = Math.max(pause + PAUSE_IS_NOTICED_MS, this.gap)
  }
}

function askTheController(line: Line, group: number) {
  const question = [((FIRST_GROUP | group) << 1) | COMMAND, DEVICE_ITSELF, QUERY_APPLICATION_CONTROLLER]
  for (let asked = 0; asked < 2; asked++) line.say(question, AFTER_THE_CONTROLLERS_MS)
}

function askTheLamp(line: Line, target: ButtonTarget, lit: boolean) {
  const ask = (opcode: number, gap: number) => line.say([addressOf(target) | COMMAND, opcode], gap)
  if (target.scope === 'short') return ask(QUERY_LEVEL, AFTER_AN_ANSWER_MS)
  ask(QUERY_POWER_ON, lit ? AFTER_AN_ANSWER_MS : AFTER_A_FRAME_MS)
  if (!lit) ask(QUERY_PRESENT, AFTER_AN_ANSWER_MS)
}

export function sentBy(deed: ButtonDeed, group: number | null, lit: boolean): Sent {
  const line = new Line()
  if (group !== null) askTheController(line, group)
  if (deed.condition.kind === 'lamp') askTheLamp(line, deed.condition.target, lit)
  const steps = lit ? deed.lit : deed.dark
  for (let at = 0; at < steps.length; ) {
    if (steps[at].command === 'pause') {
      line.wait(steps[at++].pause_ms ?? 0)
      continue
    }
    const { frames, steps: taken } = unit(steps[at], steps[at + 1], lit)
    frames.forEach((frame, index) => line.say(frame, index + 1 < frames.length ? AFTER_A_FRAME_MS : BETWEEN_COMMANDS_MS))
    at += taken
  }
  return line.sent
}

export interface SentRow {
  when: string | null
  sent: Sent
}

export function sentRows(deed: ButtonDeed, group: number | null): SentRow[] {
  const half = (one: ButtonDeed, way: string | null): SentRow[] => {
    const when = (state: string) => (way === null ? state : `${way}, ${state}`)
    if (one.condition.kind === 'always') return [{ when: way, sent: sentBy(one, group, true) }]
    return [
      { when: when('if it is on'), sent: sentBy(one, group, true) },
      { when: when('if it is off'), sent: sentBy(one, group, false) },
    ]
  }
  return deed.back ? [...half(deed, 'clockwise'), ...half(deed.back, 'counter-clockwise')] : half(deed, null)
}

const SECOND = 1000
const GRAIN = 10

export function timeTaken(ms: number): string {
  const grain = Math.max(Math.round(ms / GRAIN), 1) * GRAIN
  return grain < SECOND ? `about ${grain} ms` : `about ${(grain / SECOND).toFixed(1)} s`
}
