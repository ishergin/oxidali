import assert from 'node:assert/strict'
import test from 'node:test'

import type { HclSays, Room, RoomRowRead } from '../src/api/types.js'
import { asHeard, byHclNow, canGoByHcl, goesByHcl, levelOf, onlyColourHere, whatTheySay } from '../src/screens/hcl-row-view.js'
import { bodyOf, withChange, withEdit, NO_EDITS } from '../src/screens/rooms-view.js'
import { ALONE, UNSENSED } from './room-fixtures.js'

const lamp = (id: number) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id })
const says = (schedule_id: string, level: number | null): HclSays => ({ schedule_id, level })
const row = (more: Partial<RoomRowRead> = {}): RoomRowRead => ({ target: lamp(1), usual: 150, night: null, pause_ms: null, nightlight: false, ...ALONE, usual_by_hcl: true, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: true, ...more })
const room = (id: number, only_colour_from: string[], rows: RoomRowRead[] = []): Room => ({ id, revision: 1, name: `Room ${id}`, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, only_colour_from, rows, keys: [] })

test('a light goes by HCL only while it has a number of its own', () => {
  assert.deepEqual([row(), row({ usual: null }), row({ usual_by_hcl: false })].map(goesByHcl), [true, false, false])
})

test('a light is offered to go by HCL where a schedule leads its brightness, and where it goes so already', () => {
  const byNumber = { usual_by_hcl: false }
  assert.equal(canGoByHcl(row({ ...byNumber, hcl_says: [says('evening', null)] })), true)
  assert.equal(canGoByHcl(row(byNumber)), false)
  assert.equal(canGoByHcl(row({ ...byNumber, usual: null, hcl_says: [says('evening', 80)] })), false)
  assert.equal(canGoByHcl(row()), true)
  assert.equal(canGoByHcl(row(byNumber), row()), true)
  assert.equal(canGoByHcl(row({ ...byNumber, usual: null }), row()), false)
})

test('a light by HCL tells the number it would come on at now', () => {
  assert.deepEqual(byHclNow(row({ hcl_says: [says('evening', 200)] }), null), { number: '23 % now', note: null, trouble: null })
  assert.deepEqual(byHclNow(row({ hcl_says: [says('morning', null)] }), null), { number: '5.8 % now', note: '“morning” says nothing now', trouble: null })
  assert.deepEqual(byHclNow(row(), null), { number: '5.8 %', note: null, trouble: 'no schedule leads its brightness' })
})

test('a schedule that says no light is told as off', () => {
  assert.equal(byHclNow(row({ hcl_says: [says('evening', 0)] }), null).number, 'off now')
  assert.equal(whatTheySay(row({ hcl_says: [says('evening', 0)] })), '“evening” says off now.')
})

test('lamps of a group that hear different schedules are told each number once', () => {
  assert.equal(byHclNow(row({ hcl_says: [says('a', 200), says('b', 170), says('c', 200)] }), null).number, '23 % and 10 % now')
  assert.deepEqual(byHclNow(row({ hcl_says: [says('a', 200), says('b', null)] }), null), { number: '23 % and 5.8 % now', note: '“b” says nothing now', trouble: null })
})

test('a light that burns at another brightness says at which', () => {
  const evening = row({ hcl_says: [says('evening', 200)] })
  assert.equal(byHclNow(evening, 170).note, 'burns at 10 %')
  assert.equal(byHclNow(evening, 200).note, null)
  assert.equal(byHclNow(row({ hcl_says: [says('evening', 170)] }), 171).note, null, 'both are printed alike')
  assert.equal(byHclNow(row({ hcl_says: [says('evening', null)] }), 200).note, '“evening” says nothing now, burns at 23 %')
})

test('lamps of a group no schedule leads come on at the number of the row, and the row says so', () => {
  const shelf = row({ hcl_says: [says('evening', 200)], hcl_leads_all: false })
  assert.equal(byHclNow(shelf, null).number, '23 % and 5.8 % now')
  assert.equal(byHclNow(shelf, 150).note, null)
  assert.equal(whatTheySay(shelf), '“evening” says 23 % now. No schedule leads the other lamps of the group: they come on at this number.')
})

test('the panel says what each schedule says, and who gives the number at night', () => {
  const both = [says('evening', 200), says('shelf', null)]
  const night = 'At night the “Night” column gives the number, never the schedule.'
  assert.equal(whatTheySay(row({ hcl_says: both, night: 3 })), `“evening” says 23 % now, “shelf” says nothing now. ${night}`)
  assert.equal(whatTheySay(row({ hcl_says: both })), '“evening” says 23 % now, “shelf” says nothing now.', 'an empty night cell gives no number')
  assert.equal(whatTheySay(row({ night: 3 })), `Now no schedule leads its brightness, so it comes on at this number. ${night}`)
})

test('an unsaved room goes on telling what the schedules say now', () => {
  const polled = room(1, [], [row({ usual_by_hcl: false, hcl_says: [says('evening', 90)], hcl_leads_all: false })])
  const draft = room(1, [], [row({ usual: 20 }), row({ target: lamp(2) })])
  const [known, added] = asHeard(draft, polled).rows
  assert.deepEqual(known, { ...draft.rows[0], hcl_says: [says('evening', 90)], hcl_leads_all: false })
  assert.deepEqual([added, asHeard(draft, undefined)], [draft.rows[1], draft])
})

test('a schedule names the rooms whose lamps take only its colour', () => {
  assert.deepEqual(onlyColourHere('evening', [room(1, ['evening', 'shelf']), room(2, ['shelf']), room(3, ['evening'])]).map(({ id }) => id), [1, 3])
})

test('a lamp burns at its own level and a group at the one all its lit lamps share', () => {
  const levels = new Map([[1, 200], [2, 200], [3, 90], [4, null]])
  const members = new Map([[1, [1, 2, 4]], [2, [1, 3]], [3, [4]]])
  const at = (target: Parameters<typeof levelOf>[0]) => levelOf(target, levels, members)
  const group = (id: number) => at({ scope: 'group', adapter_id: 0, id })
  assert.deepEqual([at(lamp(3)), at(lamp(4)), at(lamp(9)), group(1), group(2), group(3), group(9), at({ scope: 'cluster_channel', id: 1 })], [90, null, null, 200, null, null, null, null])
})

test('a row is sent with who gives its usual number, and one that stays off goes by nothing', () => {
  const sent = (one: RoomRowRead) => bodyOf(room(1, ['evening'], [one]), 1).rows[0]
  assert.equal(sent(row({ hcl_says: [says('evening', 200)] })).usual_by_hcl, true)
  assert.equal(sent(row({ usual: null })).usual_by_hcl, false)
  assert.equal('hcl_says' in sent(row()), false)
  assert.equal('only_colour_from' in bodyOf(room(1, ['evening']), 1), false)
})

test('giving a row to the schedule is an edit to save, and what the schedule says is not', () => {
  const held = room(1, [], [row({ usual_by_hcl: false })])
  assert.equal(withEdit(NO_EDITS, held, withChange(held, lamp(1), { usual_by_hcl: true })).size, 1)
  assert.equal(withEdit(NO_EDITS, held, { ...held, only_colour_from: ['evening'], rows: [row({ usual_by_hcl: false, hcl_says: [says('evening', 9)] })] }).size, 0)
})
