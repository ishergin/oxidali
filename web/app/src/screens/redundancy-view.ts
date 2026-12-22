import type { RedundancyState } from '../api/types.js'
import { pad2 } from '../format.js'

type TakeoverBlock = RedundancyState['takeover_blocked_by']

export type AskedWhom = {
  who: string
  hint: string
  answer: 'answers' | 'no answer yet' | null
}

const GROUP_HINT =
  'The device group that holds only the controllers; buttons ask it too. Joined by itself once a button is found.'
const UNPROVED_HINT =
  "The controllers' group first, then the whole segment, until the group has answered once."
const SEGMENT_HINT = "No button has been found on this bus, so there is no controllers' group to ask yet."

export function askedWhom(asks: boolean, group: number | null, confirmed: boolean): AskedWhom {
  if (group === null) return { who: 'the whole segment', hint: SEGMENT_HINT, answer: null }
  const who = `group ${group}`
  if (!asks) return { who, hint: GROUP_HINT, answer: null }
  return confirmed
    ? { who, hint: GROUP_HINT, answer: 'answers' }
    : { who, hint: UNPROVED_HINT, answer: 'no answer yet' }
}

function named(shorts: number[]): string {
  const names = shorts.map((short) => `SA\u00a0${pad2(short)}`)
  const last = names.pop() ?? ''
  return names.length === 0 ? `Button ${last} answers` : `Buttons ${names.join(', ')} and ${last} answer`
}

export function takeoverWarning(blockedBy: TakeoverBlock, buttons: number[], group: number | null): string | null {
  if (blockedBy !== 'armed_buttons') return null
  const cause = `${named(buttons)} the question to the whole segment, so a dead controller looks alive.`
  const end =
    group === null
      ? 'This ends by itself once the controllers have a group of their own and the other one answers in it: check that it is on, runs the same version and knows these buttons, and that this controller pulls its configuration.'
      : `This ends by itself once the other controller answers in group\u00a0${group}: check that it is on, runs the same version and knows these buttons.`
  return `${cause} ${end}`
}
