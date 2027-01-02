import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'

import { api, ApiError } from '../api/client'
import type { KeyAddress, Night, NightHours, NightSettings, Room } from '../api/types'
import { subscribe } from '../api/ws'
import { Clock, Num, NumberText } from '../components/number-text'
import { Chips } from '../components/chips'
import { Loaded } from '../components/loaded'
import { type Option } from '../components/options'
import { Select } from '../components/select'
import { SwitchLine } from '../components/switch'
import { Card, FieldRow } from '../components/ui'
import { usePoll } from '../hooks'
import { errorMessage, notify } from '../toast'
import { typedOptional } from '../typed'
import { Places } from './key-fields'
import type { NightVerb } from './key-form'
import type { Lights } from './key-names'
import { gestureOf, keyTitle, targetName } from './key-view'
import type { WallKeys } from './room-keys'
import { calledBy, listText } from './room-keys-view'
import {
  ANY_KEY,
  DARK_MINUTES,
  type KeyPlight,
  type NightAct,
  type OwnNight,
  QUIET_MINUTES,
  begins,
  columnOf,
  countsFrom,
  eveningKeys,
  hoursOf,
  hoursText,
  keyCode,
  leadersOf,
  mayTakeAlong,
  nightTold,
  nightlightsOf,
  roomNow,
  turnRefusal,
} from './night-view'
import { nothingAtNight, rowKey, sentence, withChange } from './rooms-view'

const PRESS = 'short_press'

export function useNight() {
  const night = usePoll(api.night)
  const { refreshOnEvent } = night
  useEffect(() => subscribe(['rooms'], () => void refreshOnEvent()), [refreshOnEvent])
  return night
}

export function wallKeyName(wall: WallKeys, { short_address: short, instance, gesture }: KeyAddress): string {
  const title = wall.devices.find((device) => device.short === short)?.cells.find((cell) => cell.instance === instance)?.title ?? keyTitle(instance, undefined)
  return [calledBy(short, wall.nameOf(short)), title, ...(gesture === PRESS ? [] : [gestureOf(gesture)[1]])].join(', ')
}

const whyNotTurned = (e: unknown) => (e instanceof ApiError && turnRefusal(e.code, e.body)) || errorMessage(e)

function Turn({ acts, locked, turned }: { acts: readonly NightAct[]; locked: boolean; turned: (night: Night) => void }) {
  const [busy, setBusy] = useState(false)
  const first = useRef<HTMLButtonElement>(null)
  const pressed = useRef(0)
  useEffect(() => {
    if (pressed.current >= acts.length && document.activeElement === document.body) first.current?.focus()
  }, [acts.length])
  const turn = async ({ way, where }: NightAct) => {
    setBusy(true)
    try {
      turned(await api.turnNight(way, where))
    } catch (e) {
      notify('Night', 'failed', whyNotTurned(e))
    } finally {
      setBusy(false)
    }
  }
  const press = (act: NightAct, index: number) => {
    if (busy) return
    pressed.current = index
    void turn(act)
  }
  return (
    <>
      {acts.map((act, index) => (
        <button key={index} class={`btn sm${index > 0 ? ' ghost' : ''}`} disabled={locked} aria-disabled={busy} ref={index === 0 ? first : undefined} onClick={() => press(act, index)}>
          {act.label}
        </button>
      ))}
    </>
  )
}

export function NightPanel({ night, rooms, lights, wall, locked, turned }: { night: Night; rooms: readonly Room[]; lights: Lights; wall: WallKeys; locked: boolean; turned: (night: Night) => void }) {
  const { title, text, acts } = nightTold({ night, rooms, holdsUp: lights.holdsUpTheNight, keyName: (key) => wallKeyName(wall, key) })
  return (
    <section class="card nowbox">
      <b role="status">{title}</b>
      <span>{text}</span>
      <span class="ln1">
        <Turn acts={acts} locked={locked} turned={turned} />
        {!night.clock_is_set && (
          <a class="btn sm ghost" href="#/settings/time">
            Set the time
          </a>
        )}
      </span>
    </section>
  )
}

export function NightUnread({ error }: { error: string }) {
  return (
    <Card as="section" title="Night">
      <Loaded what="the night" data={null} error={error} />
    </Card>
  )
}

function UntilHours({ hours, change }: { hours: NightHours; change: (part: Partial<NightHours>) => void }) {
  return (
    <>
      <span class="ln1">
        <Clock label="Night ends, Monday to Friday" value={hours.until_weekday} change={(until_weekday) => change({ until_weekday })} /> Mon to Fri
      </span>
      <span class="ln1">
        <Clock label="Night ends, Saturday and Sunday" value={hours.until_weekend} change={(until_weekend) => change({ until_weekend })} /> Sat, Sun
      </span>
    </>
  )
}

function HouseKeys({ night, verb, wall }: { night: Night; verb: NightVerb; wall: WallKeys }) {
  return night.keys
    .filter((key) => key.verb === verb)
    .map((key) => (
      <span key={keyCode(key)}>
        Key <a href={`#/input-devices/${key.short_address}/keys`}>{wallKeyName(wall, key)}</a>,{' '}
      </span>
    ))
}

function Setting({ title, children }: { title: string; children: ComponentChildren }) {
  return (
    <div class="nset">
      <span class="rowhint">{title}</span>
      {children}
    </div>
  )
}

export function NightSettingsCard({ night, settings, wall, locked, change }: { night: Night; settings: NightSettings; wall: WallKeys; locked: boolean; change: (part: Partial<NightSettings>) => void }) {
  const isLed = (verb: NightVerb) => night.keys.some((key) => key.verb === verb)
  return (
    <Card as="section" title="When it is night">
      <fieldset disabled={locked}>
        <Setting title="By itself, when the last lamp has gone off">
          <span class="ln1">
            <span class="pz">
              not before <Clock label="Night begins not before" value={settings.not_before} change={(not_before) => change({ not_before })} />
            </span>
            <span class="pz">
              dark for <Num label="Minutes dark" {...DARK_MINUTES} value={settings.dark_minutes} change={(dark_minutes) => change({ dark_minutes })} /> min
            </span>
          </span>
          <span class="rowhint">Counts from {countsFrom(settings)} on: a house left at noon is empty, not asleep.</span>
        </Setting>
        <Setting title="At the latest">
          <span class="ln1">
            <Clock label="Night begins at the latest" value={settings.at_latest} change={(at_latest) => change({ at_latest })} />
            <span class="pz">
              if no key was pressed for{' '}
              <Num label="Minutes without a key" {...QUIET_MINUTES} value={settings.quiet_minutes} change={(quiet_minutes) => change({ quiet_minutes })} /> min
            </span>
          </span>
        </Setting>
        <Setting title="Until">
          <UntilHours hours={settings} change={change} />
          {isLed('good_morning') && (
            <span>
              Or at once: <HouseKeys night={night} verb="good_morning" wall={wall} />
              Home Assistant, a rule, this page
            </span>
          )}
          <span class="rowhint">A room whose night begins by itself can have its own hours: Edit, “Night here”.</span>
        </Setting>
        <Setting title="At once">
          <span>
            {isLed('good_night') ? <HouseKeys night={night} verb="good_night" wall={wall} /> : 'A key with “Good night”, '}Home Assistant, a rule, this page
          </span>
        </Setting>
        <Setting title="Does not hold up the night">
          <span>Nightlights, lamps in no room, lamps that do not answer</span>
          <SwitchLine
            text="Ask lamps of unknown state once, just before the night"
            on={settings.asks_lamps}
            onToggle={() => change({ asks_lamps: !settings.asks_lamps })}
          />
          <span class="rowhint">After a restart only. Without it such a lamp counts as dark.</span>
        </Setting>
      </fieldset>
    </Card>
  )
}

const WAYS = [
  ['with_the_house', 'With the whole house'],
  ['by_itself', 'By itself'],
] as const

const ONE_KEY = 'Another key only darkens the room.'
const EVERY_KEY = 'Put out from a page or Home Assistant, it only goes dark.'

const PLIGHTS: Record<KeyPlight, readonly [string, string | null]> = {
  puts_out: ['', null],
  begins_it: [', Good night', 'This key begins the night here at once. After any other key it comes only at the latest hour or with the house.'],
  only_lights: [', does not switch it off', 'This key does not switch the room off, so the night here comes only at the latest hour or with the house.'],
  gone: [', leads this room no more', 'Until another is chosen, any key counts.'],
}

const WHOSE_HOURS = [
  ['house', 'As the house'],
  ['own', 'Its own'],
] as const

function OwnMinutes({ value, common, change }: { value: number | null; common: number; change: (minutes: number | null) => void }) {
  return (
    <NumberText
      label="Minutes dark; empty is as the house"
      value={value}
      read={(raw) => typedOptional(raw, DARK_MINUTES)}
      placeholder={String(common)}
      change={change}
    />
  )
}

function OwnNightFields({ night, room, held, rooms, wall, house, change }: { night: OwnNight; room: Room; held: Room['keys']; rooms: readonly Room[]; wall: WallKeys; house: NightSettings; change: (part: Partial<OwnNight>) => void }) {
  const keys = eveningKeys(held, night.key)
  const chosen = night.key === null ? ANY_KEY : keyCode(night.key)
  const plight = keys.find(({ code }) => code === chosen)?.plight ?? 'puts_out'
  const [, warning] = PLIGHTS[plight]
  const { hours } = night
  const nameOf = (id: number) => rooms.find((one) => one.id === id)?.name ?? `room ${id}`
  const free: Option<number>[] = mayTakeAlong(rooms, room).map(({ id, name }) => ({ value: id, label: name }))
  return (
    <>
      <FieldRow label="Switched off with" hint={night.key === null || plight === 'gone' ? EVERY_KEY : ONE_KEY}>
        <Select
          label="Key that ends the evening here"
          value={chosen}
          choices={[...keys.map(({ code, key, plight }) => [code, `${wallKeyName(wall, key)}${PLIGHTS[plight][0]}`] as const), [ANY_KEY, 'any key'] as const]}
          pick={(code) => change({ key: keys.find((one) => one.code === code)?.key ?? null })}
        />
        {warning && <span class="lost">{warning}</span>}
      </FieldRow>
      <FieldRow label="Dark for">
        <OwnMinutes value={night.dark_minutes} common={house.dark_minutes} change={(dark_minutes) => change({ dark_minutes })} />
        <span class="unit">min</span>
      </FieldRow>
      <FieldRow label="Hours">
        <Chips label="Hours" choices={WHOSE_HOURS} on={hours === null ? 'house' : 'own'} pick={(whose) => change({ hours: whose === 'own' ? hoursOf(house) : null })} />
        {hours === null && <span>{hoursText(house)}</span>}
      </FieldRow>
      {hours !== null && (
        <>
          <FieldRow label="Not before, at the latest">
            <Clock label="Not before" value={hours.not_before} change={(not_before) => change({ hours: { ...hours, not_before } })} />
            <Clock label="At the latest" value={hours.at_latest} change={(at_latest) => change({ hours: { ...hours, at_latest } })} />
          </FieldRow>
          <FieldRow label="Until">
            <UntilHours hours={hours} change={(part) => change({ hours: { ...hours, ...part } })} />
          </FieldRow>
        </>
      )}
      <FieldRow label="Takes along" hint="The way to the bathroom.">
        <Places label="a room" values={night.takes_along} text={nameOf} groups={[{ label: 'Rooms', options: free }]} most={rooms.length} optional change={(takes_along) => change({ takes_along })} />
      </FieldRow>
    </>
  )
}

function Nightlights({ room, lights, change }: { room: Room; lights: Lights; change: (room: Room) => void }) {
  const held = nightlightsOf(room).map(({ target }) => target)
  const set = (values: typeof held) => {
    const wanted = new Set(values.map(rowKey))
    change(room.rows.reduce((left, { target }) => withChange(left, target, { nightlight: wanted.has(rowKey(target)) }), room))
  }
  const options = room.rows.map(({ target }) => ({ value: target, label: targetName(target, lights.names) }))
  return (
    <FieldRow label="Nightlights" hint="They do not hold up the night, and “Good night” leaves them alone.">
      <Places label="a nightlight" values={held} text={(target) => targetName(target, lights.names)} groups={[{ label: 'Lights', options }]} most={room.rows.length} optional change={set} />
    </FieldRow>
  )
}

export function NightHere({
  room,
  held,
  keys,
  rooms,
  night,
  lights,
  wall,
  locked,
  change,
  turned,
}: {
  room: Room
  held: Room
  keys: Room['keys']
  rooms: readonly Room[]
  night: Night
  lights: Lights
  wall: WallKeys
  locked: boolean
  change: (room: Room) => void
  turned: (night: Night) => void
}) {
  const leaders = leadersOf(rooms, room.id)
  const isNight = columnOf(night, room.id) === 'night'
  const act: NightAct = { way: isNight ? 'end' : 'begin', label: isNight ? 'End it here' : 'Begin the night here', where: { scope: 'rooms', room_ids: [room.id] } }
  const own = room.night.begins === 'by_itself' ? room.night : null
  return (
    <Card as="section" title="Night here">
      <FieldRow label="Now" hint="In this room only.">
        <span>{roomNow(night, room.id)}</span>
        <Turn acts={[act]} locked={locked} turned={turned} />
      </FieldRow>
      <fieldset disabled={locked}>
        {leaders.length > 0 && own === null ? (
          <FieldRow label="Begins" hint={`${sentence(listText(leaders.map(({ name }) => name)))} ${leaders.length > 1 ? 'take' : 'takes'} this room along. Change it there.`}>
            <span>
              With{' '}
              {leaders.map(({ id, name }, index) => (
                <span key={id}>
                  {index > 0 && ' or '}
                  <a href={`#/rooms/${id}`}>{name}</a>
                </span>
              ))}
              , or with the whole house if that comes first
            </span>
          </FieldRow>
        ) : (
          <FieldRow label="Begins" hint={own ? 'When its last lamp has gone off.' : 'When the last lamp of the house has gone off.'}>
            <Chips label="Begins" choices={WAYS} on={room.night.begins} pick={(way) => change({ ...room, night: begins(way, held.night) })} />
          </FieldRow>
        )}
        {own ? (
          <OwnNightFields night={own} room={room} held={keys} rooms={rooms} wall={wall} house={night.settings} change={(part) => change({ ...room, night: { ...own, ...part } })} />
        ) : (
          leaders.length === 0 && (
            <FieldRow label="Hours">
              <span>{hoursText(night.settings)}</span>
              <a href="#/rooms">Rooms</a>
            </FieldRow>
          )
        )}
        <Nightlights room={room} lights={lights} change={change} />
      </fieldset>
      {nothingAtNight(room) && (
        <div class="foot">
          <span class="lost">No light is on at night here. The key gives the usual light at night too.</span>
        </div>
      )}
    </Card>
  )
}
