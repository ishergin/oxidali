import type {
  RedundancyNotTaken,
  RedundancyRefusalReason,
  RedundancyReplication,
  RedundancyState,
} from '../api/types.js'
import { pad2 } from '../format.js'

export const PROBE_INTERVAL_MS = { min: 250, max: 60_000 }
export const MISSED_PROBES = { min: 1, max: 5 }

type TakeoverBlock = RedundancyState['takeover_blocked_by']

export type AskedWhom = {
  who: string
  hint: string
  answer: 'has answered' | 'no answer yet' | null
}

const GROUP_HINT =
  'The device group that holds only the controllers; buttons ask it too. Joined by itself once a button is found.'
const UNPROVED_HINT =
  "The controllers' group first, then the whole segment, until the group has answered once."
const SEGMENT_HINT =
  "There is no controllers' group to ask yet: no button has been found on this bus. The answer names nobody, so a device this controller does not know would hide a dead one."

export function askedWhom(asks: boolean, group: number | null, confirmed: boolean): AskedWhom {
  if (group === null) return { who: 'the whole segment', hint: SEGMENT_HINT, answer: null }
  const who = `group ${group}`
  if (!asks) return { who, hint: GROUP_HINT, answer: null }
  return confirmed
    ? { who, hint: GROUP_HINT, answer: 'has answered' }
    : { who, hint: UNPROVED_HINT, answer: 'no answer yet' }
}

function named(shorts: number[]): string {
  const names = shorts.map((short) => `SA\u00a0${pad2(short)}`)
  const last = names.pop() ?? ''
  return names.length === 0 ? `Button ${last} answers` : `Buttons ${names.join(', ')} and ${last} answer`
}

function whoHidesADeadOne(blockedBy: NonNullable<TakeoverBlock>, buttons: number[], group: number | null): string {
  if (blockedBy === 'armed_buttons') return `${named(buttons)} the question to the whole segment`
  return `Group\u00a0${group} was silent and something else on the bus answered for the whole segment`
}

export function takeoverWarning(blockedBy: TakeoverBlock, buttons: number[], group: number | null): string | null {
  if (blockedBy === null) return null
  const cause = `${whoHidesADeadOne(blockedBy, buttons, group)}, so a dead controller looks alive.`
  const end =
    group === null
      ? 'This ends by itself once the controllers have a group of their own and the other one answers in it: check that it is on, runs the same version and knows these buttons, and that this controller pulls its configuration.'
      : `This ends by itself once the other controller answers in group\u00a0${group}: check that it is on, runs the same version and knows these buttons.`
  return `${cause} ${end}`
}

const SLICE_TITLES: [RegExp, string][] = [
  [/^settings$/, 'time zone'],
  [/^a\d+\/scene(\d+)$/, 'scene $1'],
  [/^a\d+\/physical_devices(_b\d+)?$/, 'physical devices'],
  [/^a\d+\//, ''],
  [/_b\d+$/, ''],
]

export function sliceTitle(name: string): string {
  const [pattern, title] = SLICE_TITLES.find(([one]) => one.test(name)) ?? [/$/, '']
  return name.replace(pattern, title).replace(/_/g, ' ')
}

export function sliceList(names: string[]): string {
  return [...new Set(names.map(sliceTitle))].join(', ')
}

const NOT_TAKEN: Record<RedundancyNotTaken, string> = {
  waiting: 'The other controller has been told and will take them.',
  leading: 'They go to the other controller once it is back and drives the bus.',
  not_paired: 'Redundancy is off here or no peer address is set, so there is nobody to give them to.',
  peer_unreachable: 'The other controller does not answer over the network. They are kept here until it does.',
  peer_redundancy_disabled: 'Redundancy is switched off on the other controller. Enable it there.',
  peer_without_peer_url:
    'The other controller has no peer address, so it cannot fetch them. Set the address of this one there.',
  peer_too_old: 'The firmware of the other controller cannot take them. Update it.',
  peer_cannot_read: 'The firmware of the other controller cannot read them. Update it.',
  peer_device_unknown: 'They name a lamp or a button the other controller does not know. Scan the bus there.',
  peer_device_in_use:
    'They remove a lamp or a button the other controller still uses. Unbind the lamp from its virtual lamp or delete the actions of the button there.',
}

const REFUSED: Record<RedundancyRefusalReason, string> = {
  unreadable: 'The firmware of this controller cannot read them. Update it.',
  device_unknown: 'They name a lamp or a button this controller does not know. Scan the bus here.',
  device_in_use:
    'They remove a lamp or a button this controller still uses. Unbind the lamp from its virtual lamp or delete the actions of the button here.',
  unknown: 'The reason is not known to this version of the page.',
}

export function pendingText(replication: RedundancyReplication): string | null {
  if (replication.pending.length === 0) return null
  const reason = NOT_TAKEN[replication.not_taken ?? 'waiting']
  return `Changed here while this controller drove the bus: ${sliceList(replication.pending)}. ${reason}`
}

export function refusedText(replication: RedundancyReplication): string | null {
  const { refused } = replication
  if (refused.length === 0) return null
  const slicesOf = (why: RedundancyRefusalReason) => sliceList(refused.filter((row) => row.why === why).map((row) => row.slice))
  const parts = [...new Set(refused.map((row) => row.why))].map((why) => `${slicesOf(why)}. ${REFUSED[why]}`)
  return `Offered by the other controller and not taken: ${parts.join(' Also not taken: ')}`
}

export function conflictText(replication: RedundancyReplication): string | null {
  if (replication.conflicts === 0) return null
  const what = sliceList(replication.conflict_slices)
  return `Both controllers had changed the same settings: ${what}. The other controller's version stays and what was changed here is gone. Check them and repeat the change if you still need it.`
}

export function replicationCounters(replication: RedundancyReplication): Record<string, number> {
  const { pending: _pending, not_taken: _reason, conflict_slices: _slices, refused: _refused, ...counters } = replication
  return counters
}
