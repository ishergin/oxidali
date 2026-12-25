import assert from 'node:assert/strict'
import test from 'node:test'

import type { ButtonCandidate, ButtonUpdate, ButtonUpdateState } from '../src/api/types.js'
import {
  buttonsText,
  emptyText,
  firmwareRows,
  isRunning,
  type KnownButton,
  outcomeHint,
  outcomeTitle,
  refusalText,
  retryable,
  sendingText,
  shownUpdate,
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
  const lost = update('interrupted', { 5: 'interrupted' })
  assert.equal(shownUpdate({ package: null, update: lost }, null), lost, 'the file is gone, the outcome is not')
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
  assert.equal(outcomeHint(ended, () => 'stairs', '1.1'), 'stairs works as before, on 1.0.')
  assert.equal(outcomeTitle(update('completed', { 5: 'no_answer', 6: 'refused' })), '1 did not answer, 1 refused the file')
  assert.equal(outcomeHint(update('completed', { 5: 'updated' }), () => '', '1.1'), null)
  assert.equal(outcomeTitle(update('cancelled', { 5: 'cancelled' })), 'Update to 1.1 cancelled')
  assert.equal(outcomeTitle(update('interrupted', { 5: 'interrupted' })), 'Update to 1.1 interrupted')
})

const names = (short: number) => ({ 5: 'hall', 9: 'stairs' })[short] ?? 'desk'

test('a mixed ending says of each button what it runs', () => {
  const cancelled = update('cancelled', { 5: 'updated', 9: 'cancelled' })
  assert.equal(outcomeTitle(cancelled), '1 updated, 1 cancelled')
  assert.equal(outcomeHint(cancelled, names, '1.1'), 'stairs works as before, on 1.0.')
  const interrupted = update('interrupted', { 5: 'verdict_unknown', 9: 'interrupted' })
  assert.equal(outcomeTitle(interrupted), '1 interrupted, 1 not confirmed')
  assert.equal(
    outcomeHint(interrupted, names, '1.1'),
    'This controller could not finish it. stairs works as before, on 1.0. hall runs 1.1, but whether it stays was not read. Scan the input devices later. Start again when it drives the bus.',
  )
  const [row] = firmwareRows([candidate(5)], known, '1.1', interrupted)
  assert.deepEqual([row.version, row.state.text], ['1.1', '1.1 not confirmed'])
  assert.equal(outcomeHint(update('cancelled', { 5: 'cancelled', 9: 'cancelled' }), names, null), 'The buttons stay on the firmware they had.')
})

test('an update whose file is gone asks for the file and not for the bus', () => {
  const lost = update('interrupted', { 5: 'interrupted', 9: 'interrupted' })
  assert.equal(
    outcomeHint(lost, names, null),
    'This controller could not finish it. The buttons stay on the firmware they had. The controller has no file. Choose it again.',
  )
})

test('only a button that can take the file now is offered it again', () => {
  const ended = update('completed', { 5: 'updated', 6: 'went_back', 9: 'refused', 12: 'no_answer', 13: 'verdict_unknown', 14: 'incomplete' })
  const now = [candidate(5, 'up_to_date'), candidate(6), candidate(9), candidate(12), candidate(13)]
  assert.deepEqual(retryable(ended, now, '1.1'), [6, 12])
  assert.deepEqual(retryable(ended, now, null), [], 'there is no file to send')
})

test('a list not read, a list that failed and an empty one are three things', () => {
  assert.equal(emptyText(null, null), 'Loading the buttons…')
  assert.equal(emptyText(null, 'timeout'), 'Could not read the buttons: timeout')
  assert.equal(emptyText([], null), 'No DB4B button is known. Scan the input devices first.')
  assert.equal(emptyText([candidate(5)], 'timeout'), null)
})

test('the first line says what the update waits for', () => {
  const usual = 'The buttons and the light work as usual.'
  const sending = update('sending', { 5: 'receiving', 9: 'not_answering' })
  assert.deepEqual(sendingText(sending, names), { title: 'Sending 1.1', hint: `About 12 min left. ${usual}` })
  assert.equal(sendingText({ ...sending, seconds_left: 59 }, names).hint, `Less than a minute left. ${usual}`)
  assert.equal(sendingText({ ...sending, seconds_left: null }, names).hint, usual, 'an unknown pace is not a minute')
  const waiting = { ...update('sending', { 5: 'trying', 9: 'not_answering' }), seconds_left: null }
  assert.deepEqual(sendingText(waiting, names), { title: 'Waiting for stairs', hint: `It is updated if it answers within 30 min. ${usual}` })
})

test('the count reads as words', () => {
  assert.equal(buttonsText(1), '1 button')
  assert.equal(buttonsText(3), '3 buttons')
})

test('a refusal is told by its cause', () => {
  assert.equal(refusalText({ code: 'conflict', message: 'discovery_active' }), 'The bus is being scanned. Try again when the scan ends.')
  assert.equal(refusalText({ code: 'package_not_for_db4b', message: 'package_not_for_db4b' }), 'This file is for another device.')
  assert.equal(refusalText({ code: 'image_checksum', message: 'image_checksum' }), 'The file is damaged. Build or download it again.')
  assert.equal(refusalText({ message: 'The file is damaged at block 3.' }), 'The file is damaged at block 3.')
  assert.equal(refusalText({ code: 'up_to_date', message: 'button 5' }), 'SA 05 already runs this version.')
  assert.equal(refusalText({ code: 'bus_unavailable', message: 'bus_unavailable' }), 'The controller refused it: bus unavailable.')
})

test('no code of the resource reaches the operator as it is', () => {
  const codes = [
    'no_such_part', 'part_length', 'parts_missing', 'package_checksum', 'package_length', 'package_information', 'package_block',
    'package_not_for_db4b', 'image_header', 'image_checksum', 'image_hardware', 'image_for_service', 'no_package', 'button_not_found', 'no_such_update',
    'update_in_progress', 'button_update_active', 'commissioning_active', 'discovery_active', 'too_late_to_cancel',
    'identity_unknown', 'another_product', 'another_hardware', 'another_firmware', 'another_serial', 'up_to_date',
  ]
  for (const code of codes) assert.doesNotMatch(refusalText({ code, message: code }), /_|refused it/, code)
})
