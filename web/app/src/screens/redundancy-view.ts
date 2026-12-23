import type { RedundancyState } from '../api/types.js'
import { pad2 } from '../format.js'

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
