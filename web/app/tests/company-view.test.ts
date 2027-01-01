import assert from 'node:assert/strict'
import test from 'node:test'

import type { ComesOnWith, LightSource, Room, RoomLink, RoomRowRead, RoomTarget } from '../src/api/types.js'
import { companyText, countsForItsRoom, howItsRoomLeads, isOrdinary, ledFrom, neverComesOn, troubleOf, whatCanLead, withLink, withTime, withoutLink } from '../src/screens/company-view.js'
import { bodyOf, refusal } from '../src/screens/rooms-view.js'
import { UNSENSED } from './room-fixtures.js'

const lamp = (id: number): RoomTarget => ({ scope: 'virtual_lamp', adapter_id: 0, id })
const HALL: LightSource = { scope: 'room', id: 1 }
const TERRACE: RoomTarget = { scope: 'cluster_channel', id: 2 }

const names = {
  lamps: new Map([[1, 'Chandelier'], [2, 'Garland'], [3, 'Balcony lights']]),
  shorts: new Map<number, string>(),
  groups: new Map<number, string>(),
  scenes: new Map<number, string>(),
  channels: new Map([[2, 'Terrace']]),
  rooms: new Map([[1, 'Hall'], [2, 'Balcony']]),
  masters: new Map<number, string>(),
}

const row = (target: RoomTarget, comes_on_with: ComesOnWith, more: Partial<RoomRowRead> = {}): RoomRowRead => ({ target, usual: 200, night: null, pause_ms: null, nightlight: false, usual_by_hcl: false, comes_on_with, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false, ...more })
const room = (id: number, name: string, rows: RoomRowRead[]): Room => ({ id, revision: id, name, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, rows, keys: [] })
const link = (source: LightSource, when: RoomLink['when'] = 'always'): RoomLink => ({ source, when })

const OWN: ComesOnWith = { own: true, others: [] }
const BALCONY_LIGHTS = row(lamp(3), { own: false, others: [link(HALL, 'after_sunset'), link(lamp(2))] })
const ROOMS = [room(1, 'Hall', [row(lamp(1), OWN), row(lamp(2), OWN)]), room(2, 'Balcony', [BALCONY_LIGHTS])]

test('what a light comes on with is said in one line', () => {
  assert.equal(companyText(OWN, names), 'with this room')
  assert.equal(companyText({ own: true, others: [link(HALL, 'at_night')] }, names), 'with this room and Hall at night')
  assert.equal(companyText(BALCONY_LIGHTS.comes_on_with, names), 'with Hall after sunset, Garland')
  assert.equal(companyText({ own: false, others: [] }, names), 'by itself only')
  assert.deepEqual([OWN, { own: false, others: [] }, { own: true, others: [link(HALL)] }].map(isOrdinary), [true, false, false])
})

test('a room names the lights elsewhere that come on with it, and only those', () => {
  assert.deepEqual(ledFrom(1, ROOMS).map(({ room: at, target, when }) => [at.name, target, when]), [['Balcony', lamp(3), 'after_sunset']])
  assert.deepEqual(ledFrom(2, ROOMS), [])
})

test('a light is offered neither itself, nor its room, nor what it has, nor one that follows others', () => {
  const lights = [{ label: 'Lamps', options: [1, 2, 3].map((id) => ({ value: lamp(id), label: `lamp ${id}` })) }, { label: 'Cluster', options: [{ value: TERRACE, label: 'Terrace' }] }]
  const offered = (at: Room, of: RoomRowRead) => whatCanLead(at, of, ROOMS, lights).map(({ label, options }) => [label, options.map((one) => one.label)])
  assert.deepEqual(offered(ROOMS[1], BALCONY_LIGHTS), [['Lamps', ['lamp 1']], ['Cluster', ['Terrace']]])
  assert.deepEqual(offered(ROOMS[0], ROOMS[0].rows[0]), [['Rooms', ['Balcony']], ['Lamps', ['lamp 2']], ['Cluster', ['Terrace']]])
})

test('a source is added for any time, gets another time and is taken away', () => {
  const alone = row(lamp(3), OWN)
  assert.deepEqual(withLink(alone, HALL), { own: true, others: [link(HALL)] })
  assert.deepEqual(withTime(BALCONY_LIGHTS, lamp(2), 'at_night').others, [link(HALL, 'after_sunset'), link(lamp(2), 'at_night')])
  assert.deepEqual(withoutLink(BALCONY_LIGHTS, HALL), { own: false, others: [link(lamp(2))] })
})

test('a light that the table keeps dark is said to follow in vain', () => {
  const at_night: ComesOnWith = { own: true, others: [link(HALL, 'at_night')] }
  assert.match(neverComesOn(row(lamp(3), at_night)) ?? '', /at night/)
  assert.match(neverComesOn(row(lamp(3), at_night, { usual: null })) ?? '', /both columns/)
  assert.equal(neverComesOn(row(lamp(3), at_night, { night: 40 })), null)
  assert.equal(neverComesOn(BALCONY_LIGHTS), null)
  assert.equal(neverComesOn(row(lamp(3), OWN, { usual: null })), null)
})

test('what is wrong with a source is told and not sent back', () => {
  const broken = row(lamp(3), { own: true, others: [{ ...link(HALL), trouble: 'missing' }, { ...link(lamp(2)), trouble: 'cannot_lead' }, { ...link(lamp(1)), trouble: null }] })
  assert.deepEqual(broken.comes_on_with.others.map((one) => troubleOf(one)?.split(',')[0] ?? null), ['is not there any more', 'comes on with others itself or has no lamp of its own', null])
  assert.equal(companyText(broken.comes_on_with, names), 'with this room and Hall (gone), Garland (not in force), Chandelier')
  assert.deepEqual(bodyOf(room(2, 'Balcony', [broken]), 2).rows[0].comes_on_with, { own: true, others: [link(HALL), link(lamp(2)), link(lamp(1))] })
})

test('a refused source is named with its light', () => {
  const balcony = ROOMS[1]
  const said = (message: string, more: object = {}) => refusal({ message, ...more }, balcony, ROOMS, names) ?? ''
  const field = 'rows[0].comes_on_with.others[1].source'
  assert.equal(said('room_source_unknown', { field }), 'there is no Garland any more, so Balcony lights cannot come on with it.')
  assert.match(said('room_source_cannot_lead', { field }), /^Balcony lights cannot come on with Garland:/)
  assert.match(said('room_light_leads_another', { field: 'rows[0].comes_on_with.others', room_id: 1 }), /^a light in Hall comes on with Balcony lights,/)
  assert.match(said('room_links_limit_reached', { limit: 64 }), /^64 rooms and lights to come on with/)
  assert.match(said('home_place_unknown', { field: 'rows[0].comes_on_with.others[0].when' }), /sunset/)
})

test('a light the room does not lead says what puts it out', () => {
  assert.match(howItsRoomLeads(row(lamp(3), OWN)), /switch this light$/)
  assert.match(howItsRoomLeads(BALCONY_LIGHTS), /“Good night” puts it out$/)
  assert.match(howItsRoomLeads({ ...BALCONY_LIGHTS, nightlight: true }), /and “Good night” leave this light alone$/)
})

test('a light counts for its room until one of its sources is lit', () => {
  const lit = (...ids: number[]) => (target: { scope: string; id?: number }) => target.scope === 'virtual_lamp' && ids.includes(target.id ?? 0)
  const strip = row(lamp(3), { own: true, others: [link(HALL)] })
  assert.equal(countsForItsRoom(strip, ROOMS, lit(3)), true)
  assert.equal(countsForItsRoom(strip, ROOMS, lit(1, 3)), false)
  assert.equal(countsForItsRoom(row(lamp(3), { own: true, others: [link(lamp(2))] }), ROOMS, lit(2)), false)
  assert.equal(countsForItsRoom(BALCONY_LIGHTS, ROOMS, lit(3)), false, 'its room does not lead it')
  const mirrored = [room(1, 'Hall', [row(lamp(2), { own: true, others: [link({ scope: 'room', id: 2 })] })])]
  assert.equal(countsForItsRoom(strip, mirrored, lit(2)), true, 'a room lit by others leads nobody')
})
