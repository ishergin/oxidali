import assert from 'node:assert/strict'
import test from 'node:test'

import type { KeyAddress, KeyTarget, Night, NightBegins, NightScope, NightTurned, Room, RoomRowRead } from '../src/api/types.js'
import {
  BY_ITSELF,
  begins,
  columnInForce,
  countsFrom,
  eveningKeys,
  hoursText,
  keyCode,
  leadersOf,
  litText,
  mayTakeAlong,
  nightNote,
  nightTold,
  roomNow,
  settingsToSave,
  turnRefusal,
  withSettings,
} from '../src/screens/night-view.js'
import { ALONE, UNSENSED } from './room-fixtures.js'

const lamp = (id: number) => ({ scope: 'virtual_lamp' as const, adapter_id: 0, id })
const row = (id: number, more: Partial<RoomRowRead> = {}): RoomRowRead => ({ target: lamp(id), usual: 200, night: null, pause_ms: null, nightlight: false, ...ALONE, missing: false, elsewhere: [], hcl_says: [], hcl_leads_all: false, ...more })
const room = (id: number, name: string, more: Partial<Room> = {}): Room => ({ id, revision: id, name, off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, rows: [row(id)], keys: [], ...more })
const own = (part: Partial<typeof BY_ITSELF> = {}): NightBegins => ({ ...BY_ITSELF, ...part })

const HALL = room(1, 'Hall')
const KITCHEN = room(2, 'Kitchen')
const BEDROOM = room(3, 'Bedroom')
const HOUSE = [HALL, KITCHEN, BEDROOM]

const BEDSIDE: KeyAddress = { adapter_id: 0, short_address: 7, instance: 2, gesture: 'long_press_start' }
const keyName = ({ short_address, instance }: KeyAddress) => `SA ${short_address}, K${instance}`

const scope = (more: Partial<NightScope> = {}): NightScope => ({ begun: null, until: '07:00', dark_since: null, comes_at: null, latest_at: '01:00', usual_until_evening: false, ...more })
const at = (time: string | null, by: NightTurned['by'], key?: KeyAddress): NightTurned => ({ at: time, by, ...(key ? { key } : {}) })
const settings = { revision: 5, not_before: '22:30', at_latest: '01:00', until_weekday: '07:00', until_weekend: '09:00', dark_minutes: 3, quiet_minutes: 60, asks_lamps: false }

function night(more: Partial<Night> = {}, scopes: Record<number, Partial<NightScope>> = {}): Night {
  const by_room = HOUSE.map(({ id }) => ({ room_id: id, ...scope(scopes[id]) }))
  return { clock_is_set: true, everywhere: false, everybody_left: false, rooms: [], settings, house: scope(), house_ended: null, by_room, keys: [], ...more }
}

const everywhere = (begun: NightTurned, more: Partial<Night> = {}, scopes: Record<number, Partial<NightScope>> = {}) =>
  night({ everywhere: true, rooms: [1, 2, 3], house: scope({ begun }), ...more }, scopes)

const lit = (...ids: number[]) => (target: KeyTarget) => target.scope !== 'broadcast' && ids.includes(target.id)
const told = (now: Night, holdsUp: (target: KeyTarget) => boolean | null = lit(), rooms = HOUSE) => nightTold({ night: now, rooms, holdsUp, keyName })
const said = (now: Night, holdsUp?: (target: KeyTarget) => boolean | null, rooms?: Room[]) => {
  const { title, text } = told(now, holdsUp, rooms)
  return `${title}. ${text}`
}

test('usual light says what the night waits for', () => {
  assert.equal(said(night(), lit(1)), 'Usual light. The night waits for the last lamp to go off after 21:30. Lit: Hall, 1 light.')
  assert.equal(said(night({ house: scope({ dark_since: '23:09', comes_at: '23:12' }) })), 'Usual light. The house went dark at 23:09. Night at 23:12.')
  assert.equal(said(night({ house: scope({ dark_since: '14:00' }) })), 'Usual light. No lamp is on. The night comes once one has been on and gone off after 21:30, or at 01:00 if no key is pressed.')
  assert.deepEqual(told(night()).acts, [{ way: 'begin', label: 'Begin the night now', where: { scope: 'house' } }])
})

test('the lit lights are counted by rooms, and nightlights and lamps of unknown state are not among them', () => {
  const rooms = [room(1, 'Hall', { rows: [row(1), row(2), row(3, { nightlight: true })] }), KITCHEN]
  assert.equal(litText(rooms, lit(1, 2, 3)), 'Hall, 2 lights; Kitchen, 1 light')
  assert.equal(litText(rooms, lit(3)), null)
  assert.equal(litText(rooms, () => null), null)
  const many = [1, 2, 3, 4].map((id) => room(id, `Room ${id}`))
  assert.equal(litText(many, lit(1, 2, 3, 4)), '4 lights in 4 rooms')
})

test('a house everybody has left says that its sensors light nothing', () => {
  const left = night({ everybody_left: true })
  const sensed = room(1, 'Hall', { sensors: [{ source: 'dali', adapter_id: 0, short_address: 9, instance: 0, state: 'nobody' }] })
  assert.match(said(left, lit(), [sensed, KITCHEN]), /a sensor lights nothing until a key is pressed\.$/)
  assert.doesNotMatch(said(left), /Everybody/)
  assert.doesNotMatch(said(night(), lit(), [sensed]), /Everybody/)
})

test('without the time the page says that only a hand turns the night', () => {
  const { title, text } = told(night({ clock_is_set: false }))
  assert.equal(title, 'Usual light, the clock is not set')
  assert.match(text, /only they end it/)
  const begun = everywhere(at(null, 'screen'), { clock_is_set: false, house: scope({ begun: at(null, 'screen'), until: null }) })
  assert.equal(said(begun), 'Night, begun by hand. The clock is not set, so nothing begins or ends it by itself.')
  assert.match(told(night({ clock_is_set: false, rooms: [3] })).text, /^The clock is not set/)
})

test('a night ended late says who ended it and that it does not come back before the evening', () => {
  const ended = (by: NightTurned) => night({ house: scope({ usual_until_evening: true }), house_ended: by })
  assert.equal(said(ended(at('05:40', 'screen'))), 'Usual light until the next evening. The night was ended by hand at 05:40 on this page.')
  assert.equal(told(ended(at('05:40', 'key', BEDSIDE))).text, 'The night was ended by hand at 05:40 with the key SA 7, K2.')
  assert.equal(told(ended(at('05:40', 'rule'))).text, 'The night was ended at 05:40 by a rule.')
  assert.equal(told(ended(at('05:40', 'home_assistant'))).text, 'The night was ended at 05:40 from Home Assistant.')
  assert.equal(told(ended(at(null, 'other_controller'))).text, 'The night was ended on the other controller of the pair.')
  assert.equal(told(night({ house: scope({ usual_until_evening: true }) })).text, 'The night was ended.')
  assert.match(told(night({ rooms: [3], house: scope({ usual_until_evening: true }) })).text, /^The rest of the house keeps the usual light until the next evening.$/)
})

test('a night in the whole house says since when, why and until when, and ends in every room', () => {
  assert.equal(said(everywhere(at('23:12', 'dark'))), 'Night since 23:12. The last lamp had gone off. Ends at 07:00.')
  assert.equal(said(everywhere(at('01:00', 'late'))), 'Night since 01:00. It came at the latest hour. Ends at 07:00.')
  assert.equal(said(everywhere(at('03:00', 'restart'))), 'Night since 03:00. The controller started after the latest hour. Ends at 07:00.')
  assert.equal(said(everywhere(at('23:40', 'key', BEDSIDE))), 'Night since 23:40, begun by hand. Key SA 7, K2. Ends at 07:00.')
  assert.equal(said(everywhere(at('23:40', 'rule'))), 'Night since 23:40, begun by a rule. Ends at 07:00.')
  assert.equal(said(everywhere(at('23:40', 'home_assistant'))), 'Night since 23:40, begun from Home Assistant. Ends at 07:00.')
  assert.equal(said(everywhere(at(null, 'other_controller'))), 'Night. The other controller of the pair said so. Ends at 07:00.')
  const lateBedroom = everywhere(at('23:12', 'dark'), {}, { 3: { until: '10:00' } })
  assert.equal(said(lateBedroom), 'Night since 23:12. The last lamp had gone off. Ends in each room at its own time.')
  assert.deepEqual(told(everywhere(at('23:12', 'dark'))).acts, [{ way: 'end', label: 'End the night now', where: { scope: 'rooms', room_ids: [1, 2, 3] } }])
})

test('rooms that came to the night one by one share a time only if they have one', () => {
  const alike = { begun: at('23:00', 'screen') }
  const all = { everywhere: true, rooms: [1, 2, 3] }
  assert.equal(said(night(all, { 1: alike, 2: alike, 3: alike })), 'Night since 23:00, begun by hand. Ends at 07:00.')
  assert.equal(said(night(all, { 1: alike, 2: alike, 3: { begun: at('22:00', 'dark'), until: '09:00' } })), 'Night. Ends in each room at its own time.')
})

test('a night in some rooms names them, waits for the rest and is turned in the rooms the button names', () => {
  const two = night({ rooms: [2, 3] }, { 2: { begun: at('22:53', 'dark') }, 3: { begun: at('22:53', 'dark') } })
  assert.equal(said(two, lit(1)), 'Night in Kitchen and Bedroom since 22:53. The rest of the house waits for the last lamp to go off after 21:30. Lit: Hall, 1 light.')
  assert.match(told({ ...two, house: scope({ dark_since: '23:09', comes_at: '23:12' }) }).text, /^The house went dark at 23:09. Night in the rest of it at 23:12.$/)
  assert.match(told(two).text, /^No lamp is on\. The rest of the house waits until one has been on and gone off after 21:30, or until 01:00 if no key is pressed\.$/)
  assert.deepEqual(told(two).acts, [
    { way: 'begin', label: 'Begin it everywhere now', where: { scope: 'house' } },
    { way: 'end', label: 'End it in these two', where: { scope: 'rooms', room_ids: [2, 3] } },
  ])
  const one = night({ rooms: [3] }, { 3: { begun: at('22:53', 'dark') } })
  assert.equal(told(one).acts[1].label, 'End it there')
  const many = Array.from({ length: 5 }, (_, index) => room(index + 1, `Room ${index + 1}`))
  const four = nightTold({ night: night({ rooms: [1, 2, 3, 4] }), rooms: many, holdsUp: lit(), keyName })
  assert.equal(four.title, 'Night in 4 rooms')
  assert.equal(four.acts[1].label, 'End it in these rooms')
})

test('the latest hour is promised only while the controller says that it can bring the night', () => {
  const once = 'No lamp is on. The night comes once one has been on and gone off after 21:30'
  assert.equal(told(night({ house_ended: at('23:50', 'screen'), house: scope({ latest_at: null }) })).text, `${once}.`)
  assert.equal(told(night({ house_ended: at('14:00', 'screen') })).text, `${once}, or at 01:00 if no key is pressed.`)
  assert.equal(told(night({ house: scope({ latest_at: '01:50' }) })).text, `${once}, or at 01:50 if no key is pressed.`)
  const inPart = night({ rooms: [3], house: scope({ begun: at('23:12', 'dark'), latest_at: null }) })
  assert.equal(told(inPart).text, 'No lamp is on. The rest of the house waits until one has been on and gone off after 21:30.')
})

test('a nightlight that is on is not said to be off', () => {
  const rooms = [HALL, room(3, 'Bedroom', { rows: [row(3, { nightlight: true })] })]
  assert.match(told(night(), lit(3), rooms).text, /^No lamp but a nightlight is on\. The night comes once/)
  const unknown = (target: KeyTarget) => (target.scope !== 'broadcast' && target.id === 3 ? true : null)
  assert.match(told(night(), unknown, rooms).text, /^No lamp but a nightlight is known to be on\./)
})

test('a house ended late still names the rooms that can fall asleep by themselves', () => {
  const over = { usual_until_evening: true }
  const nursery = room(4, 'Nursery', { night: own() })
  const rooms = [HALL, KITCHEN, { ...BEDROOM, night: own() }, nursery]
  const ended = (more: Partial<Night> = {}) => ({ ...night({ house: scope(over), house_ended: at('05:00', 'screen'), ...more }, { 1: over, 2: over }), by_room: [1, 2, 3, 4].map((id) => ({ room_id: id, ...scope(id < 3 ? over : {}) })) })
  assert.equal(said(ended(), lit(), rooms), 'Usual light. The night was ended by hand at 05:00 on this page. Bedroom and Nursery can still fall asleep by themselves.')
  assert.equal(told(ended({ rooms: [4] }), lit(), rooms).text, 'Hall and Kitchen keep the usual light until the next evening. Bedroom can still fall asleep by itself.')
  assert.match(said(ended(), lit(), [HALL, KITCHEN, BEDROOM]), /^Usual light until the next evening\./)
})

test('rooms that keep the usual light until the evening are not said to wait', () => {
  const over = { usual_until_evening: true }
  assert.equal(said(night({}, { 3: over }), lit(1)), 'Usual light. The night waits for the last lamp to go off after 21:30. Lit: Hall, 1 light. Bedroom keeps the usual light until the next evening.')
  assert.match(told(night({ rooms: [1] }, { 2: over, 3: over }), lit(1)).text, /^The rest of the house keeps the usual light until the next evening\.$/)
  assert.match(told(night({}, { 2: over, 3: over })).text, /Kitchen and Bedroom keep the usual light until the next evening\.$/)
  assert.equal(said(night({}, { 1: over, 2: over, 3: over }), lit(1)), 'Usual light until the next evening. The night was ended.')
})

test('a lamp of unknown state is not said to be off, unless it is a nightlight', () => {
  const unknown = (target: KeyTarget) => (target.scope !== 'broadcast' && target.id === 3 ? null : false)
  assert.match(told(night(), unknown).text, /^No lamp is known to be on\. The night comes once/)
  const rooms = [HALL, room(3, 'Bedroom', { rows: [row(3, { nightlight: true })] })]
  assert.match(nightTold({ night: night(), rooms, holdsUp: unknown, keyName }).text, /^No lamp is on\./)
})

test('one column is in force only while every room is in it', () => {
  assert.equal(columnInForce(null, HOUSE), null)
  assert.equal(columnInForce(night(), HOUSE), 'usual')
  assert.equal(columnInForce(night({ rooms: [1, 2, 3] }), HOUSE), 'night')
  assert.equal(columnInForce(night({ rooms: [3] }), HOUSE), null)
})

test('a room says its own night', () => {
  const now = night({ rooms: [3] }, { 1: { comes_at: '22:53' }, 2: { usual_until_evening: true }, 3: { begun: at('22:53', 'dark') } })
  assert.deepEqual([1, 2, 3].map((id) => roomNow(now, id)), ['usual light, night at 22:53', 'usual light until the next evening', 'night since 22:53, until 07:00'])
  assert.equal(roomNow(night(), 1), 'usual light')
  assert.equal(roomNow(night({ rooms: [1] }, { 1: { until: null } }), 1), 'night')
})

test('a room says who brings its night, and takes along only rooms that come with the house', () => {
  const bedroom = { ...BEDROOM, night: own({ takes_along: [1] }) }
  const nursery = room(4, 'Nursery', { night: own({ takes_along: [1] }) })
  const rooms = [HALL, KITCHEN, bedroom, nursery]
  assert.deepEqual(rooms.map((one) => nightNote(one, rooms)), ['night with Bedroom or Nursery', null, 'night by itself', 'night by itself'])
  assert.deepEqual(leadersOf(rooms, 1).map(({ id }) => id), [3, 4])
  assert.deepEqual(mayTakeAlong(rooms, KITCHEN).map(({ id }) => id), [1])
  assert.deepEqual(mayTakeAlong(rooms, bedroom).map(({ id }) => id), [1, 2])
})

test('a room that goes back to its own night finds the one it had', () => {
  const held = own({ dark_minutes: 7 })
  assert.deepEqual(begins('with_the_house', held), { begins: 'with_the_house' })
  assert.equal(begins('by_itself', held), held)
  assert.deepEqual(begins('by_itself', { begins: 'with_the_house' }), BY_ITSELF)
})

test('the evening is ended by a key that puts the room out, and a chosen one that leads it no more is still named', () => {
  const keys = (['toggle', 'on', 'usual_on', 'off', 'dim', 'good_night'] as const).map((verb, instance) => ({ adapter_id: 0, short_address: 5, instance, gesture: 'short_press', verb, button_copy: null }))
  const listed = (chosen: KeyAddress | null) => eveningKeys(keys, chosen).map(({ key, plight }) => [key.instance, plight])
  const leading = [[0, 'puts_out'], [3, 'puts_out']]
  assert.deepEqual(listed(null), leading)
  assert.deepEqual(listed({ ...keys[3] }), leading)
  assert.deepEqual(listed(BEDSIDE), [[2, 'gone'], ...leading])
  assert.deepEqual(listed({ ...keys[1] }), [[1, 'only_lights'], ...leading])
  assert.deepEqual(listed({ ...keys[5] }), [[5, 'begins_it'], ...leading])
  assert.deepEqual(eveningKeys(keys, null)[0].key, { adapter_id: 0, short_address: 5, instance: 0, gesture: 'short_press' }, 'what leads the room is not sent back')
  assert.notEqual(keyCode(BEDSIDE), keyCode({ ...BEDSIDE, gesture: 'short_press' }))
})

test('the hours are told in one line', () => {
  assert.equal(hoursText(settings), '22:30 to 01:00, until 07:00 or 09:00')
  assert.deepEqual([countsFrom(settings), countsFrom({ ...settings, not_before: '00:15' })], ['21:30', '23:15'])
  assert.equal(hoursText({ ...settings, until_weekend: '07:00' }), '22:30 to 01:00, until 07:00')
})

test('the hours of the night are a draft until they return to what the controller holds', () => {
  const once = withSettings(null, settings, { dark_minutes: 5 })
  assert.deepEqual(once, { base: settings, draft: { ...settings, dark_minutes: 5 } })
  const polled = { ...settings, revision: 9, quiet_minutes: 90 }
  assert.deepEqual(withSettings(once, polled, { asks_lamps: true })?.base, settings, 'a draft keeps what it started from')
  assert.equal(withSettings(once, polled, { dark_minutes: 3 }), null)
  assert.equal(settingsToSave(once, polled), once, 'another change of somebody else leaves the draft')
  assert.equal(settingsToSave(once, settings), once)
  assert.equal(settingsToSave(once, { ...settings, dark_minutes: 5, revision: 9 }), null, 'what was saved elsewhere is no draft')
  assert.equal(settingsToSave(null, settings), null)
})

test('a night that was not turned says why in words', () => {
  assert.equal(turnRefusal('invalid_value', { error: 'invalid_value', message: 'room_ids', field: 'room_ids' }), 'This room is not there any more.')
  assert.equal(turnRefusal('store_failed', { error: 'store_failed' }), 'The controller cannot read the rooms now. Try again in a moment.')
  assert.equal(turnRefusal('confirmation_timeout', null), 'The controller did not answer in time; it may have done it all the same.')
  assert.equal(turnRefusal('controller_standby', undefined), null, 'the common sentence of the toast says it')
})
