import type { BySensor, HeardFromSensor, InputDeviceDetail, NightBegins, NightBySensor, Room, RoomSensor, RoomSensorAsked, SensorTrouble, UsualBySensor } from '../api/types.js'
import { pad2 } from '../format.js'
import { notTaken, type Typed } from '../typed.js'
import { timeText } from './fade-view.js'
import { calledBy } from './room-keys-view.js'

export const USUALLY: readonly (readonly [UsualBySensor, string])[] = [
  ['after_sunset', 'Switch on after sunset'],
  ['always', 'Switch on'],
  ['leave_to_key', 'Leave it to the key'],
]

export const AT_NIGHT: readonly (readonly [NightBySensor, string])[] = [
  ['always', 'Switch on'],
  ['leave_to_key', 'Leave it to the key'],
]

export const MOST_IN_A_ROOM = 4
export const HALF_LIGHT_S = { min: 0, max: 60 }

const HOLD_S = { min: 10, max: 14_400 }
const TOPIC_MOST_BYTES = 96
const KEY_MOST_BYTES = 32
const WORD_MOST_BYTES = 16
const SECONDS_PER_MINUTE = 60
const HUNDREDTHS = 100
const OCCUPANCY = 3
const SLOW_FADE_MS = 4000

export const minutesText = (seconds: number) => String(Math.round((seconds / SECONDS_PER_MINUTE) * HUNDREDTHS) / HUNDREDTHS)

export function secondsOf(typed: string): number | null {
  const text = typed.trim().replace(',', '.')
  const seconds = Math.round(Number(text) * SECONDS_PER_MINUTE)
  return text !== '' && seconds >= HOLD_S.min && seconds <= HOLD_S.max ? seconds : null
}

export function typedHold(raw: string): Typed<number> {
  const seconds = secondsOf(raw)
  return seconds === null ? notTaken(raw, `${minutesText(HOLD_S.min)} to ${minutesText(HOLD_S.max)} min`) : { value: seconds }
}

export function asked(sensor: RoomSensorAsked): RoomSensorAsked {
  if (sensor.source === 'dali') {
    const { source, adapter_id, short_address, instance } = sensor
    return { source, adapter_id, short_address, instance }
  }
  const { source, topic, key, somebody, nobody } = sensor
  return { source, topic, key, somebody, nobody }
}

export const sensorKey = (sensor: RoomSensorAsked) => JSON.stringify(asked(sensor))

const doingAtFirst = (night: NightBegins): Pick<BySensor, 'usual' | 'night'> =>
  night.begins === 'by_itself' ? { usual: 'leave_to_key', night: 'leave_to_key' } : { usual: 'after_sunset', night: 'always' }

const unheard = (sensor: RoomSensorAsked): RoomSensor => (sensor.source === 'mqtt' ? { ...sensor, state: 'unknown', said: null, trouble: null } : { ...sensor, state: 'unknown' })

export function withSensor(room: Room, held: Room, sensor: RoomSensorAsked): Room {
  const isFirst = held.sensors.length === 0 && room.sensors.length === 0
  const by_sensor = isFirst ? { ...room.by_sensor, ...doingAtFirst(room.night) } : room.by_sensor
  return { ...room, by_sensor, sensors: [...room.sensors, unheard(sensor)] }
}

export const withoutSensor = (room: Room, sensor: RoomSensorAsked): Room => ({ ...room, sensors: room.sensors.filter((one) => sensorKey(one) !== sensorKey(sensor)) })

export interface Told {
  text: string
  warn: boolean
}

const STATES: Readonly<Record<HeardFromSensor, string>> = { unknown: 'not heard yet', somebody: 'somebody is here', nobody: 'nobody is here' }

type HeardOnMqtt = Extract<RoomSensor, { source: 'mqtt' }>

const WHAT_IS_WRONG: Readonly<Record<SensorTrouble, (sensor: HeardOnMqtt) => string>> = {
  neither_word: ({ said, somebody, nobody }) => `it said “${said}”, which is ${nobody === null ? `not “${somebody}”` : `neither “${somebody}” nor “${nobody}”`}`,
  no_such_key: ({ said, key }) => `it said “${said}”, where there is no key “${key}”`,
  too_long: () => 'its message is longer than 1 KB, the controller does not read it',
}

const lastWord = (sensor: RoomSensor): string | null =>
  sensor.source === 'mqtt' && sensor.nobody === null && sensor.state === 'somebody' ? `last said “${sensor.somebody}”` : null

export function toldBy(sensor: RoomSensor, held: readonly RoomSensor[]): Told {
  const now = held.find((one) => sensorKey(one) === sensorKey(sensor))
  if (!now) return { text: 'heard once it is saved', warn: false }
  if (now.source === 'mqtt' && now.trouble !== null) return { text: WHAT_IS_WRONG[now.trouble](now), warn: true }
  return { text: lastWord(now) ?? STATES[now.state], warn: false }
}

export interface Bridge {
  enabled: boolean
  connected: boolean
}

export function whyTopicsAreSilent({ enabled, connected }: Bridge): string | null {
  if (!enabled) return 'MQTT sensors are not heard: the Home Assistant bridge is off.'
  return connected ? null : 'MQTT sensors are not heard: the controller is not connected to the broker.'
}

export interface MqttDraft {
  topic: string
  key: string
  somebody: string
  nobody: string
}

export const NO_DRAFT: MqttDraft = { topic: '', key: '', somebody: 'ON', nobody: 'OFF' }

const bytes = (text: string) => new TextEncoder().encode(text).length

export function mqttProblem(draft: MqttDraft): string | null {
  const topic = draft.topic.trim()
  if (/[+#]/.test(topic)) return 'one exact topic, without + and #'
  if (bytes(topic) > TOPIC_MOST_BYTES) return `the topic is longer than ${TOPIC_MOST_BYTES} bytes`
  if (bytes(draft.key.trim()) > KEY_MOST_BYTES) return `the key is longer than ${KEY_MOST_BYTES} bytes`
  if ([draft.somebody, draft.nobody].some((word) => bytes(word.trim()) > WORD_MOST_BYTES)) return `a word is longer than ${WORD_MOST_BYTES} bytes`
  if (draft.somebody.trim() !== '' && draft.somebody.trim() === draft.nobody.trim()) return 'somebody and nobody are the same word'
  return null
}

export function mqttSensor(draft: MqttDraft): RoomSensorAsked | null {
  const [topic, key, somebody, nobody] = [draft.topic, draft.key, draft.somebody, draft.nobody].map((text) => text.trim())
  if (topic === '' || somebody === '' || mqttProblem(draft) !== null) return null
  return { source: 'mqtt', topic, key: key || null, somebody, nobody: nobody || null }
}

export interface LineSensor {
  sensor: RoomSensorAsked
  label: string
}

export function lineSensors(devices: readonly Pick<InputDeviceDetail, 'adapter_id' | 'short_address' | 'name' | 'instances'>[]): LineSensor[] {
  return devices.flatMap(({ adapter_id, short_address, name, instances }) => {
    const seeing = instances.filter(({ instance_type: type }) => type === OCCUPANCY)
    return seeing.map(({ instance_number: instance }) => ({
      sensor: { source: 'dali', adapter_id, short_address, instance },
      label: `${calledBy(short_address, name)}${seeing.length > 1 ? `, sensor ${instance}` : ''}`,
    }))
  })
}

type NameOf = (short: number) => string | null | undefined

export function sensorName(sensor: RoomSensorAsked, beside: readonly RoomSensorAsked[], nameOf: NameOf): string {
  if (sensor.source === 'mqtt') return sensor.key === null ? sensor.topic : `${sensor.topic}, ${sensor.key}`
  const ofTheDevice = beside.filter((one) => one.source === 'dali' && one.short_address === sensor.short_address)
  return `${calledBy(sensor.short_address, nameOf(sensor.short_address))}${ofTheDevice.length > 1 ? `, sensor ${sensor.instance}` : ''}`
}

export const isOffTheLine = (sensor: RoomSensorAsked, line: readonly { short_address: number }[] | null) =>
  sensor.source === 'dali' && line !== null && !line.some(({ short_address: short }) => short === sensor.short_address)

export const sensorBadge = (sensor: RoomSensorAsked) => (sensor.source === 'mqtt' ? 'MQTT' : `SA ${pad2(sensor.short_address)}`)

export function whatNobodyKnows(sensors: readonly RoomSensorAsked[]): string | null {
  const silent = sensors.filter((sensor) => sensor.source === 'mqtt' && sensor.nobody === null)
  return silent.length > 0 ? 'A sensor without a word for nobody counts as gone at once: the time runs from its last word.' : null
}

export function tooSlowText({ sensors, by_sensor }: Pick<Room, 'sensors' | 'by_sensor'>, slowestMs: number): string | null {
  const isLitBySensor = by_sensor.usual !== 'leave_to_key' || by_sensor.night !== 'leave_to_key'
  if (sensors.length === 0 || !isLitBySensor || slowestMs < SLOW_FADE_MS) return null
  return `A sensor lights this room: whoever comes in waits ${timeText(slowestMs)} for the full light.`
}

const STATE_IN_A_WORD: Readonly<Record<HeardFromSensor, string>> = { unknown: 'not heard yet', somebody: 'somebody', nobody: 'nobody' }

export interface SensorLink {
  key: string
  name: string
  text: string
}

export const sensorLinks = ({ sensors }: Pick<Room, 'sensors'>, nameOf: NameOf): SensorLink[] =>
  sensors.map((sensor) => ({ key: sensorKey(sensor), name: sensorName(sensor, sensors, nameOf), text: lastWord(sensor) ?? STATE_IN_A_WORD[sensor.state] }))
