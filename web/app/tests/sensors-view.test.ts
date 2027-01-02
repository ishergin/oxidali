import assert from 'node:assert/strict'
import test from 'node:test'

import type { NightBegins, Room, RoomSensor, RoomSensorAsked } from '../src/api/types.js'
import { bodyOf, refusal } from '../src/screens/rooms-view.js'
import {
  type MqttDraft,
  isOffTheLine,
  lineSensors,
  minutesText,
  mqttProblem,
  mqttSensor,
  secondsOf,
  typedHold,
  sensorBadge,
  sensorKey,
  sensorLinks,
  sensorName,
  toldBy,
  tooSlowText,
  whatNobodyKnows,
  whyTopicsAreSilent,
  withSensor,
  withoutSensor,
} from '../src/screens/sensors-view.js'
import { UNSENSED } from './room-fixtures.js'

const TOPIC: RoomSensorAsked = { source: 'mqtt', topic: 'zigbee2mqtt/hall', key: 'occupancy', somebody: 'true', nobody: 'false' }
const PIR: RoomSensorAsked = { source: 'dali', adapter_id: 0, short_address: 9, instance: 2 }
const BY_ITSELF: NightBegins = { begins: 'by_itself', key: null, dark_minutes: null, hours: null, takes_along: [] }
const NAMES = { lamps: new Map(), groups: new Map(), channels: new Map(), scenes: new Map() } as unknown as Parameters<typeof refusal>[3]

const room = (more: Partial<Room> = {}): Room => ({ id: 1, revision: 4, name: 'Hall', off_order: 'reversed', pause_ms: 0, night: { begins: 'with_the_house' }, ...UNSENSED, rows: [], keys: [], ...more })
const heard = (more: Partial<Extract<RoomSensor, { source: 'mqtt' }>> = {}): RoomSensor => ({ source: 'mqtt', topic: 'zigbee2mqtt/hall', key: 'occupancy', somebody: 'true', nobody: 'false', state: 'nobody', said: 'false', trouble: null, ...more })
const draft = (more: Partial<MqttDraft> = {}): MqttDraft => ({ topic: 'hall/motion', key: '', somebody: 'ON', nobody: 'OFF', ...more })
const nameOf = (short: number) => (short === 9 ? 'Hall, ceiling' : null)

test('a room is saved with its sensors and without what they said', () => {
  const { sensors } = bodyOf(room({ sensors: [heard(), { ...PIR, state: 'somebody' }] }), 4)
  assert.deepEqual(sensors, [TOPIC, PIR])
})

test('the first sensor of a room does what suits the way its night begins', () => {
  const does = (night: NightBegins) => {
    const { usual, night: atNight } = withSensor(room({ night }), room(), PIR).by_sensor
    return [usual, atNight]
  }
  assert.deepEqual(does({ begins: 'with_the_house' }), ['after_sunset', 'always'])
  assert.deepEqual(does(BY_ITSELF), ['leave_to_key', 'leave_to_key'])
})

test('a sensor put in the place of another keeps what was chosen', () => {
  const chosen = { ...UNSENSED.by_sensor, usual: 'always', night: 'leave_to_key', night_hold_s: 60 } as const
  const held = room({ sensors: [heard()], by_sensor: chosen })
  assert.deepEqual(withSensor(withoutSensor(held, TOPIC), held, PIR).by_sensor, chosen)
  assert.deepEqual(withSensor(held, room(), PIR).by_sensor, chosen)
})

test('a sensor is taken out by what it is, whatever it said meanwhile', () => {
  const held = room({ sensors: [heard({ state: 'somebody', said: 'true' }), { ...PIR, state: 'unknown' }] })
  assert.deepEqual(withoutSensor(held, TOPIC).sensors.map(sensorKey), [sensorKey(PIR)])
  assert.deepEqual(withoutSensor(held, { ...PIR, instance: 3 }).sensors.length, 2)
})

test('a sensor tells who is there as the controller heard it', () => {
  assert.deepEqual(toldBy(heard({ state: 'unknown' }), [heard({ state: 'somebody', said: 'true' })]), { text: 'somebody is here', warn: false })
  assert.equal(toldBy(heard(), [heard({ state: 'unknown', said: null })]).text, 'not heard yet')
  assert.equal(toldBy(heard(), []).text, 'heard once it is saved')
  assert.equal(toldBy({ ...PIR, state: 'unknown' }, [{ ...PIR, state: 'nobody' }]).text, 'nobody is here')
})

test('a word that is neither of the two is shown as it came', () => {
  assert.deepEqual(toldBy(heard(), [heard({ said: 'maybe', trouble: 'neither_word' })]), { text: 'it said “maybe”, which is neither “true” nor “false”', warn: true })
  const pir = heard({ nobody: null, said: 'seen', trouble: 'neither_word' })
  assert.equal(toldBy(pir, [pir]).text, 'it said “seen”, which is not “true”')
})

test('a message without the key and one that is too long are named as such', () => {
  const alien = heard({ said: '{"battery":97}', trouble: 'no_such_key' })
  assert.deepEqual(toldBy(heard(), [alien]), { text: 'it said “{"battery":97}”, where there is no key “occupancy”', warn: true })
  assert.match(toldBy(heard(), [heard({ said: '{"a":', trouble: 'too_long' })]).text, /longer than 1 KB/)
})

test('a sensor that never says nobody is quoted, for nobody knows who is there', () => {
  const pir = heard({ nobody: null, somebody: 'motion', said: 'motion', state: 'somebody' })
  assert.deepEqual(toldBy(pir, [pir]), { text: 'last said “motion”', warn: false })
  assert.equal(toldBy(pir, [{ ...pir, state: 'unknown' }]).text, 'not heard yet')
  assert.deepEqual(sensorLinks(room({ sensors: [pir] }), nameOf).map(({ text }) => text), ['last said “motion”'])
})

test('sensors on topics are not heard without the bridge and its broker', () => {
  assert.match(whyTopicsAreSilent({ enabled: false, connected: false }) ?? '', /bridge is off/)
  assert.match(whyTopicsAreSilent({ enabled: true, connected: false }) ?? '', /not connected/)
  assert.equal(whyTopicsAreSilent({ enabled: true, connected: true }), null)
})

test('a sensor whose device the line does not know is told apart from one not read yet', () => {
  assert.deepEqual([isOffTheLine(PIR, [{ short_address: 9 }]), isOffTheLine(PIR, [{ short_address: 3 }]), isOffTheLine(PIR, null), isOffTheLine(TOPIC, [])], [false, true, false, false])
})

test('a room without sensors is saved without what they would do', () => {
  assert.equal('by_sensor' in bodyOf(room(), 4), false)
  assert.deepEqual(bodyOf(room({ sensors: [heard()] }), 4).by_sensor, UNSENSED.by_sensor)
})

test('the time without anybody is typed in minutes and kept in seconds', () => {
  assert.deepEqual([1800, 120, 30, 10, 14_400].map(minutesText), ['30', '2', '0.5', '0.17', '240'])
  assert.deepEqual(['30', '0,5', ' 0.17 ', '240'].map(secondsOf), [1800, 30, 10, 14_400])
  assert.deepEqual(['', '0.1', '241', 'long'].map(secondsOf), [null, null, null, null])
})

test('a topic is added with its words trimmed, and an empty key and no word for nobody are none', () => {
  assert.deepEqual(mqttSensor(draft({ topic: ' hall/motion ', key: ' ', nobody: '' })), { source: 'mqtt', topic: 'hall/motion', key: null, somebody: 'ON', nobody: null })
  assert.deepEqual(mqttSensor(draft({ key: 'occupancy' })), { source: 'mqtt', topic: 'hall/motion', key: 'occupancy', somebody: 'ON', nobody: 'OFF' })
})

test('a topic or a word the controller would refuse is named before it is added', () => {
  const problems: [Partial<MqttDraft>, RegExp][] = [
    [{ topic: 'hall/+/motion' }, /exact topic/],
    [{ topic: 'hall/#' }, /exact topic/],
    [{ topic: 'я'.repeat(49) }, /96 bytes/],
    [{ key: 'k'.repeat(33) }, /32 bytes/],
    [{ somebody: 's'.repeat(17) }, /16 bytes/],
    [{ nobody: 's'.repeat(17) }, /16 bytes/],
    [{ nobody: 'ON ' }, /same word/],
  ]
  for (const [more, said] of problems) {
    assert.match(mqttProblem(draft(more)) ?? '', said)
    assert.equal(mqttSensor(draft(more)), null)
  }
  assert.equal(mqttProblem(draft({ topic: 't'.repeat(96), key: 'k'.repeat(32), somebody: 's'.repeat(16) })), null)
  assert.deepEqual([draft({ topic: ' ' }), draft({ somebody: '' })].map(mqttSensor), [null, null])
})

test('only the instances that see people are offered, and named apart where a device has two', () => {
  const instances = (...types: (number | null)[]) => types.map((instance_type, instance_number) => ({ instance_number, instance_type })) as Parameters<typeof lineSensors>[0][number]['instances']
  const found = lineSensors([
    { adapter_id: 0, short_address: 9, name: 'Hall, ceiling', instances: instances(4, 3) },
    { adapter_id: 0, short_address: 3, name: null, instances: instances(1, null) },
    { adapter_id: 0, short_address: 4, name: null, instances: instances(3, 3) },
  ])
  assert.deepEqual(found.map(({ label }) => label), ['Hall, ceiling', 'SA 04, sensor 0', 'SA 04, sensor 1'])
  assert.deepEqual(found[0].sensor, { source: 'dali', adapter_id: 0, short_address: 9, instance: 1 })
})

test('a sensor is called by its device or by its topic and key', () => {
  assert.deepEqual([PIR, TOPIC, { ...TOPIC, key: null }].map((sensor) => sensorName(sensor, [], nameOf)), ['Hall, ceiling', 'zigbee2mqtt/hall, occupancy', 'zigbee2mqtt/hall'])
  const both = [PIR, { ...PIR, instance: 3 }, { ...PIR, short_address: 4 }]
  assert.deepEqual(both.map((sensor) => sensorName(sensor, both, nameOf)), ['Hall, ceiling, sensor 2', 'Hall, ceiling, sensor 3', 'SA 04'])
  assert.deepEqual([PIR, TOPIC].map(sensorBadge), ['SA 09', 'MQTT'])
  assert.deepEqual(sensorLinks(room({ sensors: [{ ...PIR, state: 'somebody' }] }), nameOf).map(({ name, text }) => [name, text]), [['Hall, ceiling', 'somebody']])
})

test('a sensor that never says nobody is told of', () => {
  assert.equal(whatNobodyKnows([TOPIC, PIR]), null)
  assert.match(whatNobodyKnows([PIR, { ...TOPIC, nobody: null }]) ?? '', /from its last word/)
})

test('a slow fade is told of where a sensor lights the room', () => {
  const sensed = room({ sensors: [heard()] })
  const onlyOut = { ...UNSENSED.by_sensor, usual: 'leave_to_key', night: 'leave_to_key' } as const
  assert.match(tooSlowText(sensed, 4000) ?? '', /waits 4\.0 s/)
  assert.equal(tooSlowText(sensed, 2800), null)
  assert.equal(tooSlowText(room(), 4000), null)
  assert.equal(tooSlowText(room({ sensors: [heard()], by_sensor: onlyOut }), 4000), null)
  assert.notEqual(tooSlowText(room({ sensors: [heard()], by_sensor: { ...onlyOut, night: 'always' } }), 4000), null)
  assert.notEqual(tooSlowText(room({ sensors: [heard()], by_sensor: { ...onlyOut, usual: 'always' } }), 4000), null)
})

test('a refused sensor is told of in words', () => {
  const said = (message: string, more: object = {}) => refusal({ message, ...more }, room(), [], NAMES) ?? ''
  assert.match(said('room_sensors_limit_reached', { limit: 16 }), /^16 MQTT sensors/)
  assert.match(said('room_sensor_unknown'), /no such sensor/)
  assert.match(said('room_sensor_topic_is_ours'), /itself speaks/)
  assert.match(said('home_place_unknown'), /sunset/)
})

test('a hold out of its range is refused with the range in minutes', () => {
  assert.deepEqual(typedHold('0,5'), { value: 30 })
  assert.deepEqual(typedHold('241'), { refusal: '241 is not taken: 0.17 to 240 min' })
  assert.deepEqual(typedHold(''), { refusal: 'a number is needed: 0.17 to 240 min' })
})
