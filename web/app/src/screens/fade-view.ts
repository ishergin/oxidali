import { isOver, opNotDone } from '../format.js'
import type { GroupMatrixRow, LampFade, Operation, OperationAccepted, Room, RoomFade, RoomFadeOutcome, RoomFadeRequest, RoomTarget } from '../api/types.js'

const TIMES_MS = [700, 1000, 1400, 2000, 2800, 4000, 5700, 8000, 11300, 16000, 22600, 32000, 45300, 64000, 90500] as const
const TENTHS_BELOW_MS = 10_000
const SECOND_MS = 1000
const MINUTE_MS = 60_000
const MOST_NAMED = 4

export const EXTENDED_UNITS = [
  [100, '0.1 s'],
  [1000, '1 s'],
  [10_000, '10 s'],
  [MINUTE_MS, '1 min'],
] as const
export const MOST_TIMES = 16

export interface FadeChoice {
  time: number | null
  extended: number | null
  rate: number | null
}

export interface Told {
  lamp: LampFade
  text: string
}

export interface FadeNote {
  lead: string
  lamps: Told[]
  more: number
  tail: string
  warn: boolean
}

export function timeText(ms: number): string {
  if (ms >= MINUTE_MS && ms % MINUTE_MS === 0) return `${ms / MINUTE_MS} min`
  const seconds = ms / SECOND_MS
  return `${ms < TENTHS_BELOW_MS ? seconds.toFixed(1) : seconds} s`
}

export const FADE_TIMES = TIMES_MS.map((ms) => [ms, timeText(ms)] as const)
export const FADE_RATES = TIMES_MS.map((ms, index) => [index + 1, timeText(ms)] as const)

export const rateText = (rate: number) => FADE_RATES.find(([value]) => value === rate)?.[1] ?? `rate ${rate}`

export function timesOf(ms: number): { times: number; unit: number } {
  const fits = EXTENDED_UNITS.filter(([unit]) => ms % unit === 0 && ms / unit <= MOST_TIMES)
  const unit = ms === 0 ? 0 : (fits[fits.length - 1]?.[0] ?? 0)
  return { times: unit === 0 ? 1 : ms / unit, unit }
}

const isBound = (lamp: LampFade) => lamp.short_address !== null
const mayHaveExtended = (lamp: LampFade) => lamp.has_extended_fade_time !== false

const shiningIn = (lamp: LampFade, { time, extended }: FadeChoice) => (time ?? lamp.fade_time_ms ?? 0) || (extended ?? lamp.extended_fade_time_ms ?? 0)

export const slowestOf = (fade: RoomFade, chosen: FadeChoice): number => Math.max(0, ...fade.lamps.filter(isBound).map((lamp) => shiningIn(lamp, chosen)))

function same(values: readonly (number | null)[]): number | null {
  const [first = null, ...rest] = values
  return rest.every((value) => value === first) ? first : null
}

export function heldByAll({ lamps }: RoomFade): FadeChoice {
  const bound = lamps.filter(isBound)
  return {
    time: same(bound.map((lamp) => lamp.fade_time_ms)),
    extended: same(bound.filter(mayHaveExtended).map((lamp) => lamp.extended_fade_time_ms)),
    rate: same(bound.map((lamp) => lamp.fade_rate)),
  }
}

function inEffect({ fade_time_ms: time, extended_fade_time_ms: extended, has_extended_fade_time: has }: LampFade): number | null {
  if (time !== 0) return time
  return has === false ? 0 : extended
}

const effectText = (ms: number | null) => {
  if (ms === null) return 'not read'
  return ms === 0 ? 'no fade' : timeText(ms)
}

const lacksTheExtended = (lamp: LampFade, { extended }: FadeChoice) => !mayHaveExtended(lamp) && (extended ?? 0) > 0

const wouldSwitchAtOnce = (lamp: LampFade, chosen: FadeChoice) => chosen.time === 0 && lacksTheExtended(lamp, chosen)

function forLamp(lamp: LampFade, chosen: FadeChoice): FadeChoice {
  return {
    time: wouldSwitchAtOnce(lamp, chosen) ? null : chosen.time,
    extended: mayHaveExtended(lamp) ? chosen.extended : null,
    rate: chosen.rate,
  }
}

function changesOf(lamp: LampFade, chosen: FadeChoice): Record<keyof FadeChoice, boolean> {
  const { time, extended, rate } = forLamp(lamp, chosen)
  const differs = (wanted: number | null, held: number | null) => wanted !== null && wanted !== held
  return {
    time: differs(time, lamp.fade_time_ms),
    extended: differs(extended, lamp.extended_fade_time_ms),
    rate: differs(rate, lamp.fade_rate),
  }
}

export function requestOf({ lamps }: RoomFade, chosen: FadeChoice): RoomFadeRequest | null {
  const changes = lamps.filter(isBound).map((lamp) => changesOf(lamp, chosen))
  const time = changes.some((one) => one.time)
  const extended = changes.some((one) => one.extended) || (time && chosen.time === 0)
  const request: RoomFadeRequest = {
    ...(time && chosen.time !== null && { fade_time_ms: chosen.time }),
    ...(extended && chosen.extended !== null && { extended_fade_time_ms: chosen.extended }),
    ...(changes.some((one) => one.rate) && chosen.rate !== null && { fade_rate: chosen.rate }),
  }
  return Object.keys(request).length > 0 ? request : null
}

function note(lead: string, lamps: readonly Told[], tail: string, warn = false): FadeNote[] {
  return lamps.length === 0 ? [] : [{ lead, lamps: lamps.slice(0, MOST_NAMED), more: Math.max(0, lamps.length - MOST_NAMED), tail, warn }]
}

const said = (text: string): FadeNote => ({ lead: text, lamps: [], more: 0, tail: '', warn: false })

function heldBefore(lamp: LampFade, changes: Record<keyof FadeChoice, boolean>): string {
  const isUsed = changes.time || lamp.fade_time_ms === 0
  const parts: [boolean, number | null, string, string][] = [
    [changes.time || (changes.extended && isUsed), inEffect(lamp), effectText(inEffect(lamp)), 'fade time'],
    [changes.extended && !isUsed, lamp.extended_fade_time_ms, lamp.extended_fade_time_ms === 0 ? 'no extended fade time' : `an extended fade time of ${effectText(lamp.extended_fade_time_ms)}`, 'extended fade time'],
    [changes.rate, lamp.fade_rate, `a fade rate of ${rateText(lamp.fade_rate ?? 0)}`, 'fade rate'],
  ]
  const changed = parts.filter(([wanted]) => wanted)
  const held = changed.flatMap(([, value, text]) => (value === null ? [] : [text]))
  const unread = changed.flatMap(([, value, , what]) => (value === null ? [what] : []))
  if (held.length === 0) return ' (not read)'
  return ` from ${held.join(' and ')}${unread.length > 0 ? ` (${unread.join(' and ')} not read)` : ''}`
}

const named = (lamps: readonly LampFade[]): Told[] => lamps.map((lamp) => ({ lamp, text: '' }))
const isOrAre = (lamps: readonly LampFade[]) => (lamps.length === 1 ? 'is' : 'are')

function differing(lamps: readonly LampFade[]): FadeNote[] {
  if (lamps.every((lamp) => inEffect(lamp) === null && lamp.fade_rate === null)) return note('', named(lamps), `${isOrAre(lamps)} not read yet.`)
  const by = (what: string, value: (lamp: LampFade) => number | null, text: (value: number | null) => string) => {
    if (lamps.every((lamp) => value(lamp) === null)) return note(`${what} is not read yet:`, named(lamps), '')
    const isOne = lamps.every((lamp) => value(lamp) === value(lamps[0]))
    return isOne ? [] : note(`${what} differs:`, lamps.map((lamp) => ({ lamp, text: ` ${text(value(lamp))}` })), '')
  }
  return [...by('The fade time', inEffect, effectText), ...by('The fade rate', (lamp) => lamp.fade_rate, (rate) => (rate === null ? 'not read' : rateText(rate)))]
}

function allHold(lamps: readonly LampFade[]): FadeNote {
  if (lamps.length === 1) return said('The lamp holds these values.')
  const isByOneValue = lamps.every((lamp) => lamp.fade_time_ms === lamps[0].fade_time_ms)
  if (isByOneValue) return said(`All ${lamps.length} lamps hold these values.`)
  return said(`All ${lamps.length} lamps change in ${effectText(inEffect(lamps[0]))}, some by the fade time and some by the extended one.`)
}

function withoutTheExtended(bound: readonly LampFade[], chosen: FadeChoice): FadeNote[] {
  const old = bound.filter((lamp) => !mayHaveExtended(lamp))
  const about = (lamps: readonly LampFade[], tail: string) => note('', named(lamps), `${lamps.length === 1 ? 'has' : 'have'} no extended fade time${tail}`)
  if (chosen.time !== 0) {
    const isAsked = old.length === bound.length || bound.some((lamp) => changesOf(lamp, chosen).extended)
    return isAsked ? about(old.filter((lamp) => lacksTheExtended(lamp, chosen)), '.') : []
  }
  if (chosen.extended === 0) return []
  const already = old.filter((lamp) => lamp.fade_time_ms === 0)
  const others = old.filter((lamp) => lamp.fade_time_ms !== 0)
  const kept = `${others.length === 1 ? 'Its' : 'Their'} fade time is left as it is.`
  return [
    ...about(already, ` and ${already.length === 1 ? 'switches' : 'switch'} at once.`),
    ...about(others, chosen.extended === null ? ' and will switch at once.' : ` and would switch at once. ${kept}`),
  ]
}

export function channelsText(names: readonly string[]): string | null {
  if (names.length === 0) return null
  if (names.length === 1) return `${names[0]} is a cluster channel: its lamps keep their own.`
  return `${names.slice(0, MOST_NAMED).join(', ')}${names.length > MOST_NAMED ? ` and ${names.length - MOST_NAMED} more` : ''} are cluster channels: their lamps keep their own.`
}

export function fadeNotes({ lamps }: RoomFade, chosen: FadeChoice): FadeNote[] {
  const bound = lamps.filter(isBound)
  const loose = lamps.filter((lamp) => !isBound(lamp))
  const changed = bound.map((lamp) => ({ lamp, changes: changesOf(lamp, chosen) })).filter(({ changes }) => changes.time || changes.extended || changes.rate)
  const will = note('Will change:', changed.map(({ lamp, changes }) => ({ lamp, text: heldBefore(lamp, changes) })), '', true)
  const told = [...(will.length > 0 || bound.length === 0 ? will : differing(bound)), ...withoutTheExtended(bound, chosen)]
  return [...(told.length > 0 || bound.length === 0 ? told : [allHold(bound)]), ...note('', named(loose), `${isOrAre(loose)} bound to no device and left out.`)]
}

const REASONS: Readonly<Record<string, readonly [string, string]>> = {
  no_extended_fade_time: ['has no extended fade time', 'have no extended fade time'],
  vl_unbound: ['is bound to no device', 'are bound to no device'],
  verify_unanswered: ['did not answer', 'did not answer'],
  verify_failed: ['did not take it', 'did not take it'],
  verify_contended: ['was answered for by several devices at once', 'were answered for by several devices at once'],
  outcome_timeout: ['did not finish in time', 'did not finish in time'],
}

const lampsOf = (rows: readonly RoomFadeOutcome[] = []) => rows.filter(({ scope }) => scope === 'virtual_lamp')

export function writtenSoFar(op: Operation, { lamps, channels }: RoomFade): string {
  const { written_total: written = 0, skipped_total: skipped = 0, failed_total: failed = 0 } = op.result ?? {}
  const done = Math.max(0, written + skipped + failed - channels.length)
  return `Writing: ${Math.min(done, lamps.length)} of ${lamps.length} lamps.`
}

interface FadeResult {
  written?: RoomFadeOutcome[]
  skipped?: RoomFadeOutcome[]
  failed?: RoomFadeOutcome[]
  written_total?: number
  skipped_total?: number
  failed_total?: number
}

function reasonsOf(rows: readonly RoomFadeOutcome[], lamps: readonly LampFade[], rest: string): FadeNote[] {
  const told = rows.flatMap(({ adapter_id, id, reason: why }) => {
    const lamp = lamps.find((one) => adapter_id === one.adapter_id && id === one.id)
    return lamp && why ? [{ lamp, why }] : []
  })
  return [...new Set(told.map(({ why }) => why))].flatMap((why) => {
    const some = told.filter((one) => one.why === why).map(({ lamp }) => ({ lamp, text: isBound(lamp) ? ` (${effectText(inEffect(lamp))})` : '' }))
    const [ofOne, ofMany] = REASONS[why] ?? [`was refused: ${why}`, `were refused: ${why}`]
    return note('', some, `${some.length === 1 ? ofOne : ofMany}${rest}.`)
  })
}

export function writtenNotes(op: Operation, { lamps, channels }: RoomFade): FadeNote[] {
  const { written = [], skipped = [], failed = [], written_total: count = 0, skipped_total = 0, failed_total = 0 } = (op.result ?? {}) as FadeResult
  const notDone = [...lampsOf(failed), ...lampsOf(skipped)]
  const isToldByLamp = op.status === 'succeeded' || count + skipped_total + failed_total >= lamps.length + channels.length
  const isDone = op.status === 'succeeded' && notDone.length === 0
  return [
    { ...said(`${count} of ${lamps.length} ${lamps.length === 1 ? 'lamp' : 'lamps'} written.`), warn: notDone.length > 0 },
    ...(isToldByLamp ? [] : [{ ...said(`Not written further: ${opNotDone(op)}.`), warn: true }]),
    ...reasonsOf(notDone, lamps, ''),
    ...reasonsOf(lampsOf(written), lamps, ' and got only what works without it'),
    ...(isDone ? differing(lamps.filter(isBound)) : []),
  ]
}

export type FadeEnding = { kind: 'done'; op: Operation } | { kind: 'refused'; why: unknown } | { kind: 'not_known' }

export async function fadeEnding(start: () => Promise<OperationAccepted>, track: (accepted: OperationAccepted) => Promise<Operation>): Promise<FadeEnding> {
  let accepted: OperationAccepted
  try {
    accepted = await start()
  } catch (why) {
    return { kind: 'refused', why }
  }
  for (;;) {
    const op = await track(accepted).catch(() => null)
    if (op && isOver(op)) return { kind: 'done', op }
    if (op === null || op.status === 'unknown') return { kind: 'not_known' }
  }
}

export const lampsKey = ({ lamps }: RoomFade): string => lamps.map(({ adapter_id, id }) => `${adapter_id}/${id}`).join()

export function extendedHint({ time, extended }: FadeChoice): string {
  if (time === null) return 'Works only when the fade time is 0.'
  if (time !== 0) return 'Not used: the fade time is not 0.'
  if (extended === null) return 'In use, because the fade time is 0: what each lamp holds.'
  return extended === 0 ? 'None, and the fade time is 0: the lamps switch at once.' : `In use: ${timeText(extended)}, because the fade time is 0.`
}

export function rateOfTheRoom({ lamps, channels }: RoomFade): string {
  const rates = lamps.filter(isBound).map((lamp) => lamp.fade_rate)
  if (rates.length === 0) return channels.length > 0 ? 'its cluster channels keep their own' : 'no lamp here holds one'
  const rate = same(rates)
  if (rate !== null) return `${rateText(rate)} from dim to full`
  return rates.every((one) => one === null) ? 'not read yet' : 'not the same in all its lamps'
}

export interface LampsOfAGear {
  adapter: number
  lamps: readonly number[]
  groups: readonly number[]
}

export function wantedGroups(rows: readonly GroupMatrixRow[], lamps: readonly number[]): number[] {
  const wanted = rows.filter((row) => lamps.includes(row.virtual_lamp_id)).flatMap(({ desired }) => desired.flatMap((is, group) => (is ? [group] : [])))
  return [...new Set(wanted)]
}

export function roomOfLamp(rooms: readonly Room[], { adapter, lamps, groups }: LampsOfAGear): Room | null {
  const holding = (holds: (target: RoomTarget) => boolean) => {
    const holdsHere = ({ target, elsewhere }: Room['rows'][number]) =>
      target.scope !== 'cluster_channel' && target.adapter_id === adapter && holds(target) && !elsewhere.some((one) => one.adapter_id === adapter && lamps.includes(one.id))
    return rooms.find((room) => room.rows.some(holdsHere)) ?? null
  }
  const byItself = holding(({ scope, id }) => scope === 'virtual_lamp' && lamps.includes(id))
  return byItself ?? holding(({ scope, id }) => scope === 'group' && groups.includes(id))
}
