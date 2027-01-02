import assert from 'node:assert/strict'
import test from 'node:test'

import type { DaliCommandResponse } from '../src/api/types.js'
import { exchangeLine, isAnswered } from '../src/screens/console-view.js'

const DONE: DaliCommandResponse = { success: true, backward_frame: 0, error: null }

test('a command that nobody answers is told as sent, not as an answer of 0', () => {
  assert.deepEqual(exchangeLine(isAnswered(0x01, 0x00), DONE), { kind: 'noans', bytes: '—', desc: 'sent' })
  assert.deepEqual(exchangeLine(isAnswered(0x01, 0x90), DONE), { kind: 'rx', bytes: '0x00', desc: 'answer' })
  assert.equal(exchangeLine(true, { ...DONE, backward_frame: 0xff }).bytes, '0xFF')
})

test('what is answered follows the address and the opcode, as the controller reads them', () => {
  assert.equal(isAnswered(0x00, 0x90), false, 'an arc level of 144')
  assert.equal(isAnswered(0x01, 0x2a), false, 'SET MAX LEVEL')
  assert.equal(isAnswered(0xff, 0x91), true, 'a broadcast query')
  assert.equal(isAnswered(0x01, 0xe7), false, 'SET TEMPORARY COLOUR TEMPERATURE')
  assert.equal(isAnswered(0x01, 0xfa), true, 'QUERY COLOUR VALUE')
  assert.equal(isAnswered(0xa3, 0xff), false, 'DTR0')
  assert.equal(isAnswered(0xa9, 0x00), true, 'COMPARE')
  assert.equal(isAnswered(0xbb, 0x00), true, 'QUERY SHORT ADDRESS')
})

test('a failure keeps its cause', () => {
  const failed = { success: false, backward_frame: 0, error: 'execution_failed' }
  assert.equal(exchangeLine(false, { ...failed, error: 'timeout' }).desc, 'no answer (timeout)')
  assert.equal(exchangeLine(true, { ...failed, backward_violation: true }).desc, 'violating frame (§8.2.5)')
  assert.equal(exchangeLine(true, { ...failed, error_code: 'bus_busy' }).desc, 'bus_busy')
  assert.equal(exchangeLine(true, failed).kind, 'err')
})
