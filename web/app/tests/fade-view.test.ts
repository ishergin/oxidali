import assert from 'node:assert/strict'
import test from 'node:test'

import type { LampFade, Operation, Room, RoomFade } from '../src/api/types.js'
import { channelsText, extendedHint, fadeEnding, fadeNotes, heldByAll, lampsKey, rateOfTheRoom, requestOf, roomOfLamp, slowestOf, timeText, timesOf, wantedGroups, writtenNotes, writtenSoFar, type FadeNote } from '../src/screens/fade-view.js'
import { ALONE, UNSENSED } from './room-fixtures.js'

const lamp = (id: number, more: Partial<LampFade> = {}): LampFade => ({
  adapter_id: 0,
  id,
  short_address: id,
  fade_time_ms: 1400,
  extended_fade_time_ms: 300,
  has_extended_fade_time: true,
  fade_rate: 7,
  ...more,
})
const UNREAD = { fade_time_ms: null, extended_fade_time_ms: null, has_extended_fade_time: null, fade_rate: null }
const room = (...lamps: LampFade[]): RoomFade => ({ lamps, channels: [] })
const LEAVE = { time: null, extended: null, rate: null }
const text = ({ lead, lamps, more, tail }: FadeNote) => [lead, lamps.map((one) => `#${one.lamp.id}${one.text}`).join(', '), more > 0 ? `+${more}` : '', tail].filter(Boolean).join(' ')
const texts = (notes: readonly FadeNote[]) => notes.map(text)

test('a time is written the way the standard prints it', () => {
  assert.deepEqual([700, 1000, 11_300, 16_000, 90_500, 60_000, 960_000, 300].map(timeText), ['0.7 s', '1.0 s', '11.3 s', '16 s', '90.5 s', '1 min', '16 min', '0.3 s'])
})

test('an extended fade time is a count of the largest unit that holds it', () => {
  assert.deepEqual([300, 1000, 1500, 16_000, 30_000, 960_000, 0].map(timesOf), [
    { times: 3, unit: 100 },
    { times: 1, unit: 1000 },
    { times: 15, unit: 100 },
    { times: 16, unit: 1000 },
    { times: 3, unit: 10_000 },
    { times: 16, unit: 60_000 },
    { times: 1, unit: 0 },
  ])
})

test('the choice starts with what all the lamps hold, and leaves alone what they do not', () => {
  assert.deepEqual(heldByAll(room(lamp(1), lamp(2))), { time: 1400, extended: 300, rate: 7 })
  assert.deepEqual(heldByAll(room(lamp(1), lamp(2, { fade_time_ms: 700, fade_rate: null }))), { time: null, extended: 300, rate: null })
  assert.deepEqual(heldByAll(room()), LEAVE)
})

test('a lamp bound to nothing and a lamp without the extended time do not spoil the common value', () => {
  const loose = lamp(3, { ...UNREAD, short_address: null })
  const old = lamp(4, { extended_fade_time_ms: null, has_extended_fade_time: false })
  assert.deepEqual(heldByAll(room(lamp(1), loose, old)), { time: 1400, extended: 300, rate: 7 })
})

test('the slowest lamp is found with the choice on top of what the lamps hold', () => {
  const extended = lamp(2, { fade_time_ms: 0, extended_fade_time_ms: 16_000 })
  assert.equal(slowestOf(room(lamp(1), lamp(2, { fade_time_ms: 4000 })), LEAVE), 4000)
  assert.equal(slowestOf(room(lamp(1), extended), LEAVE), 16_000)
  assert.equal(slowestOf(room(lamp(1), extended), { ...LEAVE, time: 700 }), 700)
  assert.equal(slowestOf(room(lamp(1), extended), { ...LEAVE, extended: 300 }), 1400)
  assert.equal(slowestOf(room(lamp(1), lamp(2, { fade_time_ms: 8000, short_address: null })), LEAVE), 1400)
  assert.equal(slowestOf(room(lamp(1, UNREAD)), LEAVE), 0)
})

test('nothing is written when every lamp holds the choice', () => {
  const same = room(lamp(1), lamp(2))
  assert.equal(requestOf(same, heldByAll(same)), null)
  assert.equal(requestOf(room(lamp(1), lamp(2, { fade_time_ms: 700 })), LEAVE), null)
  assert.equal(requestOf(room(lamp(1, { short_address: null })), { ...LEAVE, time: 700 }), null)
})

test('only a value that some lamp does not hold is written', () => {
  const mixed = room(lamp(1), lamp(2, { fade_time_ms: 0 }))
  assert.deepEqual(requestOf(mixed, { time: 1400, extended: 300, rate: 7 }), { fade_time_ms: 1400 })
  assert.deepEqual(requestOf(mixed, { time: null, extended: null, rate: 8 }), { fade_rate: 8 })
  assert.deepEqual(requestOf(mixed, { time: 1400, extended: 0, rate: 7 }), { fade_time_ms: 1400, extended_fade_time_ms: 0 })
})

test('a zero fade time never goes without the extended one it brings into force', () => {
  assert.deepEqual(requestOf(room(lamp(1)), { time: 0, extended: 300, rate: 7 }), { fade_time_ms: 0, extended_fade_time_ms: 300 })
  assert.deepEqual(requestOf(room(lamp(1)), { time: 0, extended: null, rate: null }), { fade_time_ms: 0 })
})

test('a lamp that would switch at once is told of and keeps its fade time', () => {
  const old = lamp(2, { extended_fade_time_ms: null, has_extended_fade_time: false })
  const chosen = { time: 0, extended: 30_000, rate: null }
  assert.deepEqual(texts(fadeNotes(room(lamp(1), old), chosen)), ['Will change: #1 from 1.4 s', '#2 has no extended fade time and would switch at once. Its fade time is left as it is.'])
  assert.equal(requestOf(room(old), chosen), null)
  assert.deepEqual(requestOf(room(old), { ...chosen, rate: 8 }), { fade_rate: 8 })
  assert.deepEqual(requestOf(room(old), { ...chosen, extended: 0 }), { fade_time_ms: 0, extended_fade_time_ms: 0 })
})

test('an extended time goes to a lamp of which it is not known whether it has one', () => {
  assert.deepEqual(requestOf(room(lamp(1, UNREAD)), { ...LEAVE, extended: 500 }), { extended_fade_time_ms: 500 })
})

const OLD = { extended_fade_time_ms: null, has_extended_fade_time: false }

test('a lamp without the extended time is never said to hold it', () => {
  const [one, two] = [lamp(1, OLD), lamp(2, OLD)]
  assert.deepEqual(texts(fadeNotes(room(one, two), { ...LEAVE, extended: 30_000 })), ['#1, #2 have no extended fade time.'])
  assert.deepEqual(texts(fadeNotes(room(one), { ...LEAVE, time: 0, extended: 30_000 })), ['#1 has no extended fade time and would switch at once. Its fade time is left as it is.'])
  assert.deepEqual(texts(fadeNotes(room(lamp(3), one), { time: 700, extended: 500, rate: null })), ['Will change: #3 from 1.4 s, #1 from 1.4 s', '#1 has no extended fade time.'])
  assert.deepEqual(texts(fadeNotes(room(lamp(3), one), heldByAll(room(lamp(3), one)))), ['All 2 lamps hold these values.'], 'nobody asked for it')
})

test('a zero chosen alone warns of the lamps it leaves without any fade', () => {
  const some = room(lamp(1), lamp(2, OLD), lamp(3, { ...OLD, fade_time_ms: 0 }))
  assert.deepEqual(texts(fadeNotes(some, { ...LEAVE, time: 0 })), [
    'Will change: #1 from 1.4 s, #2 from 1.4 s',
    '#3 has no extended fade time and switches at once.',
    '#2 has no extended fade time and will switch at once.',
  ])
  assert.deepEqual(texts(fadeNotes(some, { ...LEAVE, time: 0, extended: 0 })), ['Will change: #1 from 1.4 s, #2 from 1.4 s'], 'no fade was asked for')
})

test('lamps that hold the same are said to, whatever the unused extended time is', () => {
  assert.deepEqual(texts(fadeNotes(room(lamp(1), lamp(2)), heldByAll(room(lamp(1), lamp(2))))), ['All 2 lamps hold these values.'])
  assert.deepEqual(texts(fadeNotes(room(lamp(1)), heldByAll(room(lamp(1))))), ['The lamp holds these values.'])
  const unused = room(lamp(1), lamp(2, { extended_fade_time_ms: 500 }))
  assert.deepEqual(texts(fadeNotes(unused, heldByAll(unused))), ['All 2 lamps hold these values.'])
  const mixed = room(lamp(1, { fade_time_ms: 1000, extended_fade_time_ms: 0 }), lamp(2, { fade_time_ms: 0, extended_fade_time_ms: 1000 }))
  assert.deepEqual(texts(fadeNotes(mixed, heldByAll(mixed))), ['All 2 lamps change in 1.0 s, some by the fade time and some by the extended one.'])
})

test('a lamp that nobody has read yet differs from nothing', () => {
  const notes = (...lamps: LampFade[]) => texts(fadeNotes(room(...lamps), LEAVE))
  assert.deepEqual(notes(lamp(1, UNREAD)), ['#1 is not read yet.'])
  assert.deepEqual(notes(lamp(1, UNREAD), lamp(2, UNREAD)), ['#1, #2 are not read yet.'])
  assert.deepEqual(notes(lamp(1, { fade_rate: null }), lamp(2, { fade_rate: null })), ['The fade rate is not read yet: #1, #2'])
  assert.deepEqual(notes(lamp(1, { fade_rate: null })), ['The fade rate is not read yet: #1'])
})

test('lamps that differ are named with the time that is in effect in each', () => {
  const mixed = room(lamp(1), lamp(2, { fade_time_ms: 0 }), lamp(3, UNREAD), lamp(4, { fade_time_ms: 0, extended_fade_time_ms: 0, fade_rate: 5 }))
  assert.deepEqual(texts(fadeNotes(mixed, heldByAll(mixed))), [
    'The fade time differs: #1 1.4 s, #2 0.3 s, #3 not read, #4 no fade',
    'The fade rate differs: #1 5.7 s, #2 5.7 s, #3 not read, #4 2.8 s',
  ])
})

test('before the write every lamp that changes is named with what it has now', () => {
  const mixed = room(lamp(1), lamp(2, { fade_time_ms: 0, fade_rate: 5 }), lamp(3, UNREAD))
  assert.deepEqual(texts(fadeNotes(mixed, { time: 1400, extended: null, rate: 7 })), ['Will change: #2 from 0.3 s and a fade rate of 2.8 s, #3 (not read)'])
  const halfRead = room(lamp(1, { ...UNREAD, fade_time_ms: 1000 }))
  assert.deepEqual(texts(fadeNotes(halfRead, { time: 1400, extended: null, rate: 7 })), ['Will change: #1 from 1.0 s (fade rate not read)'])
  assert.deepEqual(texts(fadeNotes(room(lamp(1)), { time: 1400, extended: 500, rate: 7 })), ['Will change: #1 from an extended fade time of 0.3 s'])
  assert.deepEqual(texts(fadeNotes(room(lamp(1, { extended_fade_time_ms: 0 })), { ...LEAVE, extended: 500 })), ['Will change: #1 from no extended fade time'])
  assert.deepEqual(texts(fadeNotes(room(lamp(1, { fade_time_ms: 0 })), { time: 0, extended: 500, rate: 7 })), ['Will change: #1 from 0.3 s'])
})

test('a long list names four lamps and counts the others', () => {
  const many = room(...[1, 2, 3, 4, 5, 6].map((id) => lamp(id)))
  assert.deepEqual(texts(fadeNotes(many, { ...LEAVE, time: 700 })), ['Will change: #1 from 1.4 s, #2 from 1.4 s, #3 from 1.4 s, #4 from 1.4 s +2'])
})

test('lamps bound to nothing are named and left out', () => {
  const loose = lamp(9, { ...UNREAD, short_address: null })
  assert.deepEqual(texts(fadeNotes(room(lamp(1), loose), LEAVE)), ['The lamp holds these values.', '#9 is bound to no device and left out.'])
  assert.deepEqual(texts(fadeNotes(room(loose), LEAVE)), ['#9 is bound to no device and left out.'])
})

test('cluster channels keep their own', () => {
  assert.equal(channelsText([]), null)
  assert.equal(channelsText(['stairs']), 'stairs is a cluster channel: its lamps keep their own.')
  assert.equal(channelsText(['a', 'b', 'c', 'd', 'e']), 'a, b, c, d and 1 more are cluster channels: their lamps keep their own.')
})

const op = (told: Operation['result'], status = 'failed'): Operation => {
  const result = told && { skipped_total: told.skipped?.length ?? 0, failed_total: told.failed?.length ?? 0, ...told }
  return { operation_id: 'op', type: 'room_fade', status, result }
}
const outcome = (id: number, reason?: string) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id, short_address: id, reason })

test('while it runs the line counts the lamps, and the channels are not lamps', () => {
  const fade = { lamps: [lamp(1), lamp(2), lamp(3)], channels: [4] }
  assert.equal(writtenSoFar(op({ written_total: 1, skipped_total: 1, failed_total: 0 }), fade), 'Writing: 1 of 3 lamps.')
  assert.equal(writtenSoFar(op({ written_total: 0, skipped_total: 1, failed_total: 2 }), fade), 'Writing: 2 of 3 lamps.')
  assert.equal(writtenSoFar(op(undefined), fade), 'Writing: 0 of 3 lamps.')
})

test('after it every lamp that did not take the value is named with why and what is known of it', () => {
  const fade = { lamps: [lamp(1), lamp(2, { fade_time_ms: 0 }), lamp(3), lamp(4)], channels: [4] }
  const channel = { scope: 'cluster_channel' as const, id: 4, reason: 'cluster_channel' }
  const done = op({ written_total: 1, failed: [outcome(2, 'verify_unanswered')], skipped: [channel, outcome(3, 'no_extended_fade_time'), outcome(4, 'no_extended_fade_time')] })
  const notes = writtenNotes(done, fade)
  assert.deepEqual(texts(notes), ['1 of 4 lamps written.', '#2 (0.3 s) did not answer.', '#3 (1.4 s), #4 (1.4 s) have no extended fade time.'])
  assert.equal(notes[0].warn, true)
  assert.deepEqual(texts(writtenNotes(op({ written_total: 1 }, 'succeeded'), room(lamp(1)))), ['1 of 1 lamp written.'])
  assert.deepEqual(texts(writtenNotes(op({ written_total: 0, failed: [outcome(1, 'bus_busy')] }), room(lamp(1)))), ['0 of 1 lamp written.', '#1 (1.4 s) was refused: bus_busy.'])
  const stopped = { ...op({ written_total: 1 }), error: { code: 'conflict', message: 'controller_passive' } }
  const PASSIVE = 'Not written further: this controller is passive, another one has the line.'
  assert.deepEqual(texts(writtenNotes(stopped, fade)), ['1 of 4 lamps written.', PASSIVE])
  const stoppedAfterOne = { ...op({ written_total: 1, skipped: [channel], failed: [outcome(2, 'verify_unanswered')] }), error: stopped.error }
  assert.deepEqual(texts(writtenNotes(stoppedAfterOne, fade)), ['1 of 4 lamps written.', PASSIVE, '#2 (0.3 s) did not answer.'], 'two were never tried')
})

test('a lamp that took all but the extended time is written, and what it lacks is told', () => {
  const fade = room(lamp(1), lamp(2, OLD))
  const done = op({ written_total: 2, written: [outcome(1), outcome(2, 'no_extended_fade_time')] }, 'succeeded')
  assert.deepEqual(texts(writtenNotes(done, fade)), ['2 of 2 lamps written.', '#2 (1.4 s) has no extended fade time and got only what works without it.'])
  assert.equal(writtenNotes(done, fade)[0].warn, false)
})

test('a lamp is found by its adapter and its number', () => {
  const far = { ...lamp(1, { fade_time_ms: 700 }), adapter_id: 1 }
  const refused = op({ written_total: 1, failed: [{ ...outcome(1, 'verify_failed'), adapter_id: 1 }] })
  assert.deepEqual(texts(writtenNotes(refused, room(lamp(1), far))), ['1 of 2 lamps written.', '#1 (0.7 s) did not take it.'])
})

test('a lamp changed after the write is named beside the result', () => {
  const done = op({ written_total: 2 }, 'succeeded')
  assert.deepEqual(texts(writtenNotes(done, room(lamp(1), lamp(2, { fade_time_ms: 700 })))), ['2 of 2 lamps written.', 'The fade time differs: #1 1.4 s, #2 0.7 s'])
})

test('a result belongs to the lamps it was written into', () => {
  assert.equal(lampsKey(room(lamp(1), lamp(2))), lampsKey(room(lamp(1, UNREAD), lamp(2))))
  assert.notEqual(lampsKey(room(lamp(1), lamp(2))), lampsKey(room(lamp(1))))
  assert.notEqual(lampsKey(room(lamp(1))), lampsKey(room({ ...lamp(1), adapter_id: 1 })))
})

test('a write that was taken is never called refused', async () => {
  const accepted = { operation_id: 'op', type: 'room_fade', status: 'accepted' as const }
  const taken = async () => accepted
  const kind = async (track: () => Promise<Operation>) => (await fadeEnding(taken, track)).kind
  assert.equal(await kind(async () => op({}, 'failed')), 'done')
  assert.equal(await kind(async () => op({}, 'timed_out')), 'done')
  const told = [op({}, 'running'), op({}, 'running'), op({}, 'succeeded')]
  assert.equal(await kind(async () => told.shift()!), 'done', 'a write that takes long is waited for')
  assert.equal(told.length, 0)
  const cut = [op({}, 'running')]
  assert.equal(await kind(async () => cut.shift() ?? Promise.reject(new Error('the network is gone'))), 'not_known')
  assert.equal(await kind(async () => op(undefined, 'unknown')), 'not_known')
  assert.equal(await kind(() => Promise.reject(new Error('the network is gone'))), 'not_known')
  const why = new Error('409')
  assert.deepEqual(await fadeEnding(() => Promise.reject(why), async () => op({})), { kind: 'refused', why })
})

test('the row of the extended time says which of the two times is in use', () => {
  const hint = (time: number | null, extended: number | null) => extendedHint({ time, extended, rate: null })
  assert.equal(hint(null, 300), 'Works only when the fade time is 0.')
  assert.equal(hint(700, 300), 'Not used: the fade time is not 0.')
  assert.equal(hint(0, 30_000), 'In use: 30 s, because the fade time is 0.')
  assert.equal(hint(0, 0), 'None, and the fade time is 0: the lamps switch at once.')
  assert.equal(hint(0, null), 'In use, because the fade time is 0: what each lamp holds.')
})

test('a key that dims says how fast its lamps go', () => {
  assert.equal(rateOfTheRoom(room(lamp(1), lamp(2))), '5.7 s from dim to full')
  assert.equal(rateOfTheRoom(room(lamp(1), lamp(2, { fade_rate: 8 }))), 'not the same in all its lamps')
  assert.equal(rateOfTheRoom(room(lamp(1, UNREAD))), 'not read yet')
  assert.equal(rateOfTheRoom(room(lamp(1), lamp(2, UNREAD))), 'not the same in all its lamps')
  assert.equal(rateOfTheRoom({ lamps: [], channels: [4] }), 'its cluster channels keep their own')
  assert.equal(rateOfTheRoom(room(lamp(1, { short_address: null }))), 'no lamp here holds one')
})

test('the room of a lamp is the one that names it, and then the one that names a group it is in', () => {
  const holds = (id: number, target: Room['rows'][number]['target']): Room => ({
    id, revision: 1, name: `room ${id}`, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, keys: [],
    rows: [{ target, usual: 200, night: null, pause_ms: null, nightlight: false, ...ALONE, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false }],
  })
  const rooms = [holds(1, { scope: 'group', adapter_id: 0, id: 3 }), holds(2, { scope: 'virtual_lamp', adapter_id: 0, id: 5 }), holds(3, { scope: 'cluster_channel', id: 5 }), holds(4, { scope: 'virtual_lamp', adapter_id: 1, id: 6 })]
  const roomOf = (lamps: number[], groups: number[]) => roomOfLamp(rooms, { adapter: 0, lamps, groups })?.id ?? null
  assert.equal(roomOf([5], [3]), 2)
  assert.equal(roomOf([6], [3]), 1)
  assert.equal(roomOf([6], [2]), null)
  assert.equal(roomOf([], []), null)
  rooms[0].rows[0].elsewhere = [{ adapter_id: 0, id: 6, room_id: 7 }]
  assert.equal(roomOf([6], [3]), null, 'the group is of this room, the lamp of another')
  assert.equal(roomOf([7], [3]), 1)
})

test('a lamp is in the groups it was put in, applied or not', () => {
  const row = (id: number, ...desired: boolean[]) => ({ virtual_lamp_id: id, name: '', desired, applied: [true, true, true] })
  const rows = [row(1, false, true, false), row(2, true, false, false), row(3, false, true, true)]
  assert.deepEqual(wantedGroups(rows, [1, 3]), [1, 2])
  assert.deepEqual(wantedGroups(rows, []), [])
})
