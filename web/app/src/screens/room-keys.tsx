import { useEffect, useRef, useState } from 'preact/hooks'

import { ApiError, api } from '../api/client'
import type { InputDeviceSummary, KeyRow, Room } from '../api/types'
import { subscribe } from '../api/ws'
import { ADAPTER, pad2 } from '../format'
import { RECONCILE_MS, usePoll, useTick } from '../hooks'
import type { InputFeedPayload } from '../rule-feed'
import { errorMessage } from '../toast'
import { Shape } from './button-keys'
import { stored } from './key-editor'
import { Select } from './key-fields'
import { type RoomChoice, WAYS, type Way, roomChoicesFor, wayOf } from './key-form'
import type { Lights } from './key-names'
import { ROOM_TEXT, gestureOf, rulesText } from './key-view'
import { type DeviceLink, busy, calledBy, devicesInRoom, lowerFirst, takenText } from './room-keys-view'
import { readCells } from './set-on-keys'
import { keyReads, useWallKeys } from './wall-keys'

const WAIT_S = 30
const MS_PER_SECOND = 1000
const HALF_SECOND_MS = 500
const CHOOSING: ReadonlySet<string> = new Set(['short_press', 'double_press', 'long_press_start'])

export type WallKeys = ReturnType<typeof useRoomKeys>

export function useRoomKeys() {
  const { data, reload } = useWallKeys(['input', 'rules'], busy)
  const all = data?.all ?? []
  const nameOf = (short: number) => all.find((row) => row.short_address === short)?.name
  return { all, devices: data?.devices ?? [], nameOf, reload }
}

interface Place {
  short: number
  instance: number
  gesture: string
}

function usePressOnTheWall(heard: (place: Place) => void): { left: number; again: () => void; failed: string | null } {
  const [round, setRound] = useState(0)
  const [until, setUntil] = useState(() => Date.now() + WAIT_S * MS_PER_SECOND)
  const [failed, setFailed] = useState<string | null>(null)
  const now = useTick(HALF_SECOND_MS)
  const told = useRef(heard)
  told.current = heard
  useEffect(() => {
    setFailed(null)
    setUntil(Date.now() + WAIT_S * MS_PER_SECOND)
    api.waitForAKey(WAIT_S).catch((e) => setFailed(errorMessage(e)))
    const dispose = subscribe(['input'], (event) => {
      const { short_address: short, instance_number: instance, event: gesture } = (event.payload ?? {}) as InputFeedPayload
      if (event.type !== 'DaliInputEventObservedEvent' || short == null || instance == null) return
      if (gesture && CHOOSING.has(gesture)) told.current({ short, instance, gesture })
    })
    return () => {
      dispose()
      api.stopWaitingForAKey().catch(() => undefined)
    }
  }, [round])
  return { left: Math.max(Math.ceil((until - now) / MS_PER_SECOND), 0), again: () => setRound(round + 1), failed }
}

function useCells(row: InputDeviceSummary | undefined) {
  const short = row?.short_address ?? null
  return usePoll(() => (row ? readCells(row, keyReads) : Promise.resolve([])), RECONCILE_MS, [short]).data
}

function PressOrChoose({ wall, chosen, close }: { wall: WallKeys; chosen: (place: Place) => void; close: () => void }) {
  const { left, again, failed } = usePressOnTheWall(chosen)
  const [short, setShort] = useState<number | null>(null)
  const [key, setKey] = useState<string | null>(null)
  const [gesture, setGesture] = useState('short_press')
  const device = wall.all.find((row) => row.short_address === short) ?? wall.all[0]
  const cells = useCells(device)?.filter((cell) => !cell.knob) ?? []
  const cell = cells.find(({ instance }) => String(instance) === key) ?? cells[0]
  const gestures = cell?.gestures ?? []
  const held = gestures.find(([one]) => one === gesture)?.[0] ?? gestures[0]?.[0]
  return (
    <div class="panel">
      <b>{left > 0 ? 'Press the key on the wall now' : 'No key was pressed'}</b>
      <span class="wide">
        {failed ? (
          <span class="lost">The controller does not wait for a press: {failed}. </span>
        ) : left > 0 ? (
          `It switches nothing while this page waits, ${left} s more. `
        ) : (
          <>
            The keys on the wall switch again.{' '}
            <button class="btn sm ghost" onClick={again}>
              Wait again
            </button>{' '}
          </>
        )}
        Or choose it:
      </span>
      <span class="addrow">
        <Select
          label="Button"
          value={String(device?.short_address ?? '')}
          choices={wall.all.map(({ short_address: at, name }) => [String(at), calledBy(at, name)] as const)}
          pick={(at) => {
            setShort(Number(at))
            setKey(null)
          }}
        />
        <Select label="Key" value={String(cell?.instance ?? '')} choices={cells.map(({ instance, title }) => [String(instance), title] as const)} pick={setKey} />
        <Select label="Gesture" value={held ?? ''} choices={gestures.map(([one, text]) => [one, text] as const)} pick={setGesture} />
      </span>
      <span class="spacer" />
      <button class="btn sm ghost" onClick={close}>
        Cancel
      </button>
      <button class="btn sm" disabled={!device || !cell || !held} onClick={() => device && cell && held && chosen({ short: device.short_address, instance: cell.instance, gesture: held })}>
        Next
      </button>
    </div>
  )
}

function heldBy(error: unknown): KeyRow | null {
  if (!(error instanceof ApiError)) return null
  const { message, key } = (error.body ?? {}) as { message?: string; key?: KeyRow }
  return message === 'key_taken' && key ? key : null
}

function ChosenKey({ room, place, wall, lights, done, close }: { room: Room; place: Place; wall: WallKeys; lights: Lights; done: () => void; close: () => void }) {
  const { short, instance, gesture } = place
  const device = wall.devices.find((one) => one.short === short)
  const cells = useCells(wall.all.find((row) => row.short_address === short))
  const choices = roomChoicesFor(gesture)
  const [choice, choose] = useState<RoomChoice>(choices[choices.length - 1]?.[0] ?? 'room')
  const [asked, setWay] = useState<Way | null>(null)
  const [found, setFound] = useState<KeyRow | null>(null)
  const [why, setWhy] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const row = found ?? device?.rows.find((one) => one.instance === instance && one.gesture === gesture)
  const taken = takenText(row, room.id, lights.names)
  const led = row?.room?.room_id === room.id ? row.room.verb : null
  const way = asked ?? (led === null || led === 'dim' ? 'toggle' : wayOf(led))
  const title = cells?.find((cell) => cell.instance === instance)?.title ?? `Button ${instance}`
  const save = async () => {
    setSaving(true)
    setWhy(null)
    const verb = choice === 'room_dim' ? 'dim' : way
    try {
      const kept = await stored(api.saveKey(ADAPTER, short, instance, gesture, { room: { room_id: room.id, verb }, ...(taken !== null && { replace: true }) }))
      if (kept) return done()
    } catch (e) {
      const holder = heldBy(e)
      setFound(holder)
      setWhy(holder ? null : errorMessage(e))
    }
    setSaving(false)
  }
  return (
    <div class="panel">
      <b>
        {calledBy(short, wall.nameOf(short))}, {title}, {gestureOf(gesture)[1]}
      </b>
      <fieldset class="addrow wide" disabled={saving}>
        <Select label="Action" value={choice} choices={choices} pick={choose} />
        {choice === 'room' && <Select label="Direction" value={way} choices={WAYS} pick={(verb) => setWay(wayOf(verb))} />}
      </fieldset>
      {taken !== null && (
        <span class="wide">
          It now does <span class="lost">{taken}</span>. The room takes its place.
        </span>
      )}
      {led !== null && <span class="wide">It leads this room already: {lowerFirst(ROOM_TEXT[led])}.</span>}
      {row !== undefined && row.rules.length > 0 && (
        <span class="wide lost">
          {rulesText(row.rules)} in the rules start{row.rules.length === 1 ? 's' : ''} from it too: both will run.
        </span>
      )}
      {why && <span class="wide lost">Not saved: {why}</span>}
      <span class="spacer" />
      <button class="btn sm ghost" disabled={saving} onClick={close}>
        Cancel
      </button>
      <button class="btn sm" disabled={saving || choices.length === 0} onClick={() => void save()}>
        {taken !== null ? 'Replace' : led !== null ? 'Save' : 'Add'}
      </button>
    </div>
  )
}

function AddKey({ close, done, ...on }: { room: Room; wall: WallKeys; lights: Lights; done: () => void; close: () => void }) {
  const [place, choose] = useState<Place | null>(null)
  if (place === null) return <PressOrChoose wall={on.wall} chosen={choose} close={close} />
  return <ChosenKey key={JSON.stringify(place)} place={place} close={close} done={done} {...on} />
}

export function KeysCard({ room, wall, lights, locked, changed }: { room: Room; wall: WallKeys; lights: Lights; locked: boolean; changed: () => void }) {
  const [adding, setAdding] = useState(false)
  const devices = devicesInRoom(room.keys, wall.devices, wall.nameOf)
  const dark = room.rows.every((row) => row.usual === null)
  return (
    <section class="card">
      <header>
        <h3>Keys</h3>
        <span class="spacer" />
        <span class="rowhint">saved at once</span>
        <button class="btn sm" aria-expanded={adding} disabled={locked || dark || wall.all.length === 0} onClick={() => setAdding(!adding)}>
          Add key
        </button>
      </header>
      {devices.length === 0 && !adding && (
        <div class="empty">{dark ? 'A key can be added once the room holds a light that comes on.' : 'No key switches this room yet.'}</div>
      )}
      {devices.map(({ short, name, keys, others }) => (
        <div class="kdev" key={short}>
          <div class="kh">
            <a href={`#/input-devices/${short}/keys`}>{name}</a>
            <span class="badge addr">SA {pad2(short)}</span>
            <span class="spacer" />
            {others.length > 0 && (
              <span class="also">
                {others.join(', ')} {others.length === 1 ? 'does' : 'do'} something else
              </span>
            )}
          </div>
          {keys.map(({ instance, title, lines }) => (
            <div key={instance}>
              <div class="kn">{title}</div>
              {lines.map(({ gesture: [gesture, label, shape], does }) => (
                <div class="kline" key={gesture}>
                  <Shape shape={shape} />
                  <span class="how">{label}</span>
                  <span>{does}</span>
                  <a class="btn sm ghost" href={`#/input-devices/${short}/keys`} aria-label={`Edit ${name}, ${title}, ${label}`}>
                    Edit
                  </a>
                </div>
              ))}
            </div>
          ))}
        </div>
      ))}
      {adding && (
        <AddKey
          room={room}
          wall={wall}
          lights={lights}
          close={() => setAdding(false)}
          done={() => {
            setAdding(false)
            changed()
          }}
        />
      )}
    </section>
  )
}

export function KeysRow({ links }: { links: readonly DeviceLink[] }) {
  return (
    <tr class="keysrow">
      <th scope="row" class="in away">
        Keys
      </th>
      <td colSpan={2}>
        <span class="devs">
          {links.map(({ short, name, text }) => (
            <a class="dev" key={`${short} ${text}`} href={`#/input-devices/${short}/keys`}>
              {name} <span>{text}</span>
            </a>
          ))}
        </span>
      </td>
    </tr>
  )
}
