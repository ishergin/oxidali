import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonCandidate, ButtonUpdate, ButtonUpdateState } from '../src/api/types.js'
import {
  buttonsText,
  firmwareRows,
  isRunning,
  type KnownButton,
  outcomeHint,
  outcomeTitle,
  refusalText,
  retryable,
  shownUpdate,
  timeLeft,
} from '../src/screens/button-firmware-view.js'

const candidate = (short: number, obstacle: string | null = null, version = '1.0'): ButtonCandidate => ({
  adapter_id: 0,
  short_address: short,
  firmware_version: version,
  obstacle,
})

const known: KnownButton[] = [
  { short: 5, name: 'hall', link: 'present' },
  { short: 6, name: null, link: 'not_answering' },
  { short: 9, name: 'stairs', link: 'present' },
]

function update(phase: ButtonUpdate['phase'], states: Record<number, ButtonUpdateState>): ButtonUpdate {
  const participants = Object.entries(states).map(([short, state]) => ({
    short_address: Number(short),
    from_version: '1.0',
    state,
  }))
  return { operation_id: 'btn-fw-0-7', adapter_id: 0, version: '1.1', phase, percent: 44, seconds_left: 700, participants }
}

const held = { version: '1.1', image_bytes: 57344, gtin: '1', hardware_from: '4.1', hardware_to: '4.1' }
const table = (rows: ReturnType<typeof firmwareRows>) =>
  rows.map((row) => [row.name, row.version, row.state.text, row.selectable])

test('before an update each button says whether it can take the file', () => {
  const rows = firmwareRows([candidate(5), candidate(6), candidate(9, 'up_to_date', '1.1'), candidate(12, 'another_hardware')], known, '1.1', null)
  assert.deepEqual(table(rows), [
    ['hall', '1.0', '1.1 available', true],
    ['SA 06', '1.0', 'not answering', false],
    ['stairs', '1.1', 'up to date', false],
    ['SA 12', '1.0', 'another board', false],
  ])
  assert.deepEqual(table(firmwareRows([candidate(5)], known, null, null)), [['hall', '1.0', 'no file', false]])
})

test('during and after an update a participant shows its own state and the version it runs', () => {
  const states = { 5: 'trying', 6: 'went_back', 9: 'receiving' } as const
  const rows = firmwareRows([candidate(5), candidate(6), candidate(9), candidate(12, 'up_to_date', '1.1')], known, '1.1', update('trying', states))
  assert.deepEqual(rows.map((row) => [row.version, row.state.text]), [
    ['1.1', 'trying 1.1'],
    ['1.0', 'went back to 1.0'],
    ['1.0', 'receiving'],
    ['1.1', 'up to date'],
  ])
})

test('an ended update is shown until the operator leaves it or another file comes', () => {
  const ended = update('completed', { 5: 'updated' })
  assert.equal(shownUpdate({ package: held, update: ended }, null), ended)
  assert.equal(shownUpdate({ package: held, update: ended }, 'btn-fw-0-7'), null)
  assert.equal(shownUpdate({ package: { ...held, version: '1.2' }, update: ended }, null), null)
  assert.equal(shownUpdate({ package: held, update: null }, null), null)
})

test('a running update is shown whatever the operator left', () => {
  for (const phase of ['sending', 'trying'] as const) {
    const running = update(phase, { 5: 'receiving' })
    assert.ok(isRunning(running))
    assert.equal(shownUpdate({ package: null, update: running }, 'btn-fw-0-7'), running)
  }
  assert.ok(!isRunning(update('completed', {})))
})

test('the outcome counts each ending and names who works as before', () => {
  const ended = update('completed', { 5: 'updated', 6: 'updated', 9: 'went_back' })
  assert.equal(outcomeTitle(ended), '2 updated, 1 went back')
  assert.equal(outcomeHint(ended, () => 'stairs'), 'stairs works as before, on 1.0.')
  assert.equal(outcomeTitle(update('completed', { 5: 'no_answer', 6: 'refused' })), '1 did not answer, 1 refused the file')
  assert.equal(outcomeHint(update('completed', { 5: 'updated' }), () => ''), null)
  assert.equal(outcomeTitle(update('cancelled', { 5: 'cancelled' })), 'Update to 1.1 cancelled')
  assert.equal(outcomeTitle(update('interrupted', { 5: 'interrupted' })), 'Update to 1.1 interrupted')
})

test('a button that refused the file is not offered it again', () => {
  const ended = update('completed', { 5: 'updated', 6: 'went_back', 9: 'refused', 12: 'no_answer' })
  assert.deepEqual(retryable(ended), [6, 12])
})

test('the time and the count read as words', () => {
  assert.equal(timeLeft(700), 'About 12 min left.')
  assert.equal(timeLeft(59), 'Less than a minute left.')
  assert.equal(buttonsText(1), '1 button')
  assert.equal(buttonsText(3), '3 buttons')
})

test('a refusal is told by its cause', () => {
  assert.equal(refusalText({ code: 'conflict', message: 'discovery_active' }), 'The bus is being scanned. Try again when the scan ends.')
  assert.equal(refusalText({ code: 'package_not_for_db4b', message: 'package_not_for_db4b' }), 'This file is for another device.')
  assert.equal(refusalText({ code: 'image_checksum', message: 'image_checksum' }), 'The file is damaged. Build or download it again.')
  assert.equal(refusalText({ message: 'The file is damaged at block 3.' }), 'The file is damaged at block 3.')
})
