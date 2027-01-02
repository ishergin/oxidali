import { useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputDeviceDetail, InputDeviceSummary, Room, RoomSensor, RoomSensorAsked } from '../api/types'
import { FieldError } from '../components/notice'
import { Num, NumberText } from '../components/number-text'
import { RemoveRow } from '../components/remove-row'
import { Select } from '../components/select'
import { Badge, Card, FieldRow } from '../components/ui'
import { ADAPTER, pad2 } from '../format'
import { RECONCILE_MS, usePoll } from '../hooks'
import { EVERYBODY_LEFT } from './night-view'
import type { WallKeys } from './room-keys'
import {
  AT_NIGHT,
  HALF_LIGHT_S,
  MOST_IN_A_ROOM,
  NO_DRAFT,
  type SensorLink,
  USUALLY,
  isOffTheLine,
  lineSensors,
  minutesText,
  mqttProblem,
  mqttSensor,
  typedHold,
  sensorBadge,
  sensorKey,
  sensorName,
  toldBy,
  whatNobodyKnows,
  whyTopicsAreSilent,
  withSensor,
  withoutSensor,
} from './sensors-view'

const SOURCES = [
  ['mqtt', 'MQTT topic'],
  ['dali', 'DALI input device'],
] as const

const HOW_THE_HAND_WINS =
  'A press in the first 3 s after the sensor does not put the light out. Put out with a key, the room stays dark until it has been empty for 5 minutes, or for the time above if that is shorter. Lit or dimmed by hand, it burns the usual time, at night too.'

type Add = (sensor: RoomSensorAsked) => void

function Word({ label, value, wide, placeholder, change }: { label: string; value: string; wide?: boolean; placeholder?: string; change: (value: string) => void }) {
  return (
    <label class="lab">
      {label}
      <input class={wide ? 'txt code' : 'txt code word'} value={value} placeholder={placeholder} spellcheck={false} onInput={(e) => change(e.currentTarget.value)} />
    </label>
  )
}

function FromTheBroker({ taken, add }: { taken: ReadonlySet<string>; add: Add }) {
  const [draft, setDraft] = useState(NO_DRAFT)
  const put = (part: Partial<typeof draft>) => setDraft({ ...draft, ...part })
  const sensor = mqttSensor(draft)
  const why = mqttProblem(draft) ?? (sensor && taken.has(sensorKey(sensor)) ? 'the room listens to it already' : null)
  return (
    <>
      <span class="addrow wide">
        <Word label="Topic" wide value={draft.topic} placeholder="zigbee2mqtt/hall" change={(topic) => put({ topic })} />
        <Word label="Key in a JSON message" value={draft.key} placeholder="none" change={(key) => put({ key })} />
      </span>
      <span class="addrow wide">
        <Word label="Somebody" value={draft.somebody} change={(somebody) => put({ somebody })} />
        <Word label="Nobody" value={draft.nobody} placeholder="never says it" change={(nobody) => put({ nobody })} />
        {why && <FieldError>{why}</FieldError>}
      </span>
      <span class="spacer" />
      <button class="btn sm" disabled={sensor === null || why !== null} onClick={() => sensor && add(sensor)}>
        Add
      </button>
    </>
  )
}

async function readSensors(rows: readonly InputDeviceSummary[]) {
  const devices: InputDeviceDetail[] = []
  const unread: number[] = []
  for (const { short_address: short } of rows.filter(({ product }) => product !== 'db4b')) {
    try {
      devices.push(await api.inputDevice(ADAPTER, short))
    } catch {
      unread.push(short)
    }
  }
  return { found: lineSensors(devices), unread }
}

function FromTheLine({ wall, taken, add }: { wall: WallKeys; taken: ReadonlySet<string>; add: Add }) {
  const { data } = usePoll(() => readSensors(wall.all), RECONCILE_MS, [wall.all.map(({ short_address: short }) => short).join()])
  const [picked, pick] = useState('')
  const free = data?.found.filter(({ sensor }) => !taken.has(sensorKey(sensor))) ?? []
  const chosen = free.find(({ sensor }) => sensorKey(sensor) === picked) ?? free[0]
  if (wall.error !== null) return <FieldError>The input devices could not be read: {wall.error}</FieldError>
  if (!wall.read || !data) return <span class="wide">Loading the input devices…</span>
  return (
    <>
      <span class="addrow wide">
        {free.length === 0 && <span>{data.found.length > 0 ? 'The room listens to every sensor on the line already.' : 'No occupancy sensor is known on the line. Find it on the page Input devices.'}</span>}
        {chosen && <Select label="Sensor" value={sensorKey(chosen.sensor)} choices={free.map(({ sensor, label }) => [sensorKey(sensor), label] as const)} pick={pick} />}
        {data.unread.length > 0 && <FieldError>{data.unread.map((short) => `SA ${pad2(short)}`).join(', ')} could not be read.</FieldError>}
      </span>
      <span class="spacer" />
      <button class="btn sm" disabled={!chosen} onClick={() => chosen && add(chosen.sensor)}>
        Add
      </button>
    </>
  )
}

function AddSensor({ wall, taken, add, close }: { wall: WallKeys; taken: ReadonlySet<string>; add: Add; close: () => void }) {
  const [source, setSource] = useState<RoomSensorAsked['source']>('mqtt')
  return (
    <div class="panel">
      <span class="addrow wide">
        <Select label="Where the sensor is" value={source} choices={SOURCES} pick={setSource} />
        <span class="spacer" />
        <button class="btn sm ghost" onClick={close}>
          Cancel
        </button>
      </span>
      {source === 'mqtt' ? <FromTheBroker taken={taken} add={add} /> : <FromTheLine wall={wall} taken={taken} add={add} />}
    </div>
  )
}

interface Line {
  sensor: RoomSensor
  beside: readonly RoomSensor[]
  heard: readonly RoomSensor[]
  wall: WallKeys
  remove: () => void
}

const OFF_THE_LINE = { text: 'this input device is not on the line any more', warn: true }

function SensorLine({ sensor, beside, heard, wall, remove }: Line) {
  const name = sensorName(sensor, beside, wall.nameOf)
  const told = isOffTheLine(sensor, wall.read ? wall.all : null) ? OFF_THE_LINE : toldBy(sensor, heard)
  return (
    <div class="sline">
      <span class="swho">
        <span class="sname">{sensor.source === 'dali' ? <a href={`#/input-devices/${sensor.short_address}`}>{name}</a> : name}</span>
        <Badge cls="addr">{sensorBadge(sensor)}</Badge>
        <span class={told.warn ? 'lost' : 'how'}>{told.text}</span>
      </span>
      <RemoveRow label={`Take ${name} out of the room`} remove={remove} />
    </div>
  )
}

async function readTheBridge() {
  const { enabled } = await api.homeAssistantSettings()
  return { enabled, connected: enabled && (await api.stats()).mqtt.connected }
}

function BridgeNote() {
  const { data } = usePoll(readTheBridge, RECONCILE_MS)
  const why = data && whyTopicsAreSilent(data)
  if (!why) return null
  return (
    <div class="sline">
      <span class="lost">
        {why} <a href="#/settings/home-assistant">Home Assistant settings</a>
      </span>
    </div>
  )
}

function Hold({ label, seconds, change }: { label: string; seconds: number; change: (seconds: number) => void }) {
  return (
    <span class="pz">
      off after
      <NumberText label={label} value={seconds} text={minutesText(seconds)} read={typedHold} inputMode="decimal" change={change} />
      <span class="unit">min</span>
    </span>
  )
}

function WhatItDoes({ room, change }: { room: Room; change: (room: Room) => void }) {
  const does = room.by_sensor
  const put = (part: Partial<typeof does>) => change({ ...room, by_sensor: { ...does, ...part } })
  return (
    <>
      <FieldRow label="Usually">
        <Select label="Usually, when somebody comes in" value={does.usual} choices={USUALLY} pick={(usual) => put({ usual })} />
        <Hold label="Usually, off after, minutes" seconds={does.usual_hold_s} change={(usual_hold_s) => put({ usual_hold_s })} />
      </FieldRow>
      <FieldRow label="At night">
        <Select label="At night, when somebody comes in" value={does.night} choices={AT_NIGHT} pick={(night) => put({ night })} />
        <Hold label="At night, off after, minutes" seconds={does.night_hold_s} change={(night_hold_s) => put({ night_hold_s })} />
      </FieldRow>
      <FieldRow label="Half the light before that" hint="0 for none.">
        <Num label="Half the light, seconds" value={does.half_light_s} {...HALF_LIGHT_S} change={(half_light_s) => put({ half_light_s })} />
        <span class="unit">s</span>
      </FieldRow>
    </>
  )
}

export function SensorsCard({ room, held, heard, wall, locked, isLeft, change }: { room: Room; held: Room; heard: readonly RoomSensor[]; wall: WallKeys; locked: boolean; isLeft: boolean; change: (room: Room) => void }) {
  const [adding, setAdding] = useState(false)
  const opener = useRef<HTMLButtonElement>(null)
  const { sensors } = room
  const hasLights = room.rows.length > 0
  const isFull = sensors.length >= MOST_IN_A_ROOM
  const silent = whatNobodyKnows(sensors)
  const close = () => {
    setAdding(false)
    opener.current?.focus()
  }
  return (
    <Card
      as="section"
      title="Sensors"
      action={
        <>
          {isFull && <span class="rowhint">{MOST_IN_A_ROOM} is all a room listens to</span>}
          <button ref={opener} class="btn sm" aria-expanded={adding} disabled={locked || !hasLights || isFull} onClick={() => setAdding(!adding)}>
            Add sensor
          </button>
        </>
      }
    >
      {sensors.length === 0 && !adding && (
        <div class="empty">{hasLights ? 'No sensor here. One lights the room for whoever comes in and puts it out when nobody is left.' : 'A sensor can be added once the room holds a light.'}</div>
      )}
      <fieldset disabled={locked}>
        {sensors.map((sensor) => (
          <SensorLine key={sensorKey(sensor)} sensor={sensor} beside={sensors} heard={heard} wall={wall} remove={() => change(withoutSensor(room, sensor))} />
        ))}
        {sensors.some(({ source }) => source === 'mqtt') && <BridgeNote />}
        {adding && !isFull && (
          <AddSensor
            wall={wall}
            taken={new Set(sensors.map(sensorKey))}
            close={close}
            add={(sensor) => {
              change(withSensor(room, held, sensor))
              close()
            }}
          />
        )}
        {sensors.length > 0 && <WhatItDoes room={room} change={change} />}
      </fieldset>
      {sensors.length > 0 && (
        <div class="foot">
          <span>
            {isLeft && <span class="lost">{EVERYBODY_LEFT} </span>}
            {sensors.length > 1 && 'Any of them means somebody is here. '}
            {silent && `${silent} `}
            {HOW_THE_HAND_WINS}
          </span>
        </div>
      )}
    </Card>
  )
}

export function SensorsRow({ room, links }: { room: number; links: readonly SensorLink[] }) {
  return (
    <tr class="keysrow">
      <th scope="row" class="in away">
        Sensors
      </th>
      <td colSpan={2}>
        <span class="devs">
          {links.map(({ key, name, text }) => (
            <a class="dev" key={key} href={`#/rooms/${room}`}>
              {name} <span>{text}</span>
            </a>
          ))}
        </span>
      </td>
    </tr>
  )
}
