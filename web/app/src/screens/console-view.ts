import type { DaliCommandResponse } from '../api/types.js'
import { hex2 } from '../format.js'

const FIRST_SPECIAL = 0xa0
const LAST_SPECIAL = 0xcb
const ANSWERED_SPECIALS: readonly number[] = [0xa9, 0xb9, 0xbb, 0xc7]
const FIRST_QUERY = 0x90
const FIRST_EXTENDED = 0xe0
const FIRST_EXTENDED_QUERY = 0xed

const NONE = '—'

export interface ExchangeLine {
  kind: 'rx' | 'noans' | 'err'
  bytes: string
  desc: string
}

export function isAnswered(wire: number, command: number): boolean {
  if (wire >= FIRST_SPECIAL && wire <= LAST_SPECIAL) return ANSWERED_SPECIALS.includes(wire)
  if (wire % 2 === 0) return false
  return command >= FIRST_EXTENDED ? command >= FIRST_EXTENDED_QUERY : command >= FIRST_QUERY
}

const errText = ({ message, error_code, error }: DaliCommandResponse) => message ?? error_code ?? error ?? 'error'

export function exchangeLine(answered: boolean, response: DaliCommandResponse): ExchangeLine {
  const { success, error, backward_frame, backward_violation } = response
  if (success && error === null) {
    return answered ? { kind: 'rx', bytes: hex2(backward_frame), desc: 'answer' } : { kind: 'noans', bytes: NONE, desc: 'sent' }
  }
  if (backward_violation) return { kind: 'err', bytes: NONE, desc: 'violating frame (§8.2.5)' }
  if (error === 'timeout') return { kind: 'noans', bytes: NONE, desc: 'no answer (timeout)' }
  return { kind: 'err', bytes: NONE, desc: errText(response) }
}
