import { useEffect, useRef, useState } from 'preact/hooks'

import { ApiError, api } from '../api/client'
import type { InputDeviceSummary, KeyRow } from '../api/types'
import { connection, subscribe } from '../api/ws'
import { FieldError } from '../components/notice'
import { Select } from '../components/select'
import { Badge, Card } from '../components/ui'
import { ADAPTER, pad2 } from '../format'
import { RECONCILE_MS, usePoll, useTick } from '../hooks'
import type { InputFeedPayload } from '../rule-feed'
import { errorMessage } from '../toast'
import { Shape } from './button-keys'
import { stored } from './key-editor'
import { type RoomChoice, type Way, roomChoicesFor, verbFor, wayOf } from './key-form'
import type { Lights } from './key-names'
import { gestureOf, rulesText } from './key-view'
import { type DeviceLink, type Led, busy, calledBy, choiceToOffer, devicesInRoom, emptyText, ledBody, lowerFirst, takenText } from './room-keys-view'
import { readCells, unreadText } from './set-on-keys'
import { keyReads, useWallKeys } from './wall-keys'

const WAIT_S = 30
const MS_PER_SECOND = 1000
const HALF_SECOND_MS = 500
const CHOOSING: ReadonlySet<string> = new Set(['short_press', 'double_press', 'long_press_start'])

export type WallKeys = ReturnType<typeof useRoomKeys>

export function useRoomKeys() {
  const { data, error, reload } = useWallKeys(['input', 'rules'], busy)
  const all = data?.all ?? []
  const nameOf = (short: number) => all.find((row) => row.short_address === short)?.name
  return { all, devices: data?.devices ?? [], read: data !== null, error: data === null ? error : null, unread: data?.unread ?? [], nameOf, reload }
}

interface Place {
  short: number
  instance: number
  gesture: string
}

let lastAsked: Promise<unknown> = Promise.resolve()

function inTurn<T>(ask: () => Promise<T>): Promise<T> {
  const answer = lastAsked.then(ask)
  lastAsked = answer.catch(() => undefined)
  return answer
}

type Waiting = { state: 'offline' | 'asking' | 'over' } | { state: 'failed'; why: string } | { state: 'waiting'; left: number }

function usePressOnTheWall(heard: (place: Place) => void): { waiting: Waiting; again: () => void } {
  const [round, setRound] = useState(0)
  const [until, setUntil] = useState<number | null>(null)
  const [failed, setFailed] = useState<string | null>(null)
  const now = useTick(HALF_SECOND_MS)
  const isLive = connection.value === 'live'
  const told = useRef<(place: Place) => void>(heard)
  told.current = (place) => {
    if (until !== null && Date.now() < until) heard(place)
  }
  useEffect(() => {
    if (!isLive) return
    let wanted = true
    setFailed(null)
    inTurn(() => api.waitForAKey(WAIT_S)).then(
      () => wanted && setUntil(Date.now() + WAIT_S * MS_PER_SECOND),
      (e) => wanted && setFailed(errorMessage(e)),
    )
    return () => {
      wanted = false
      setUntil(null)
    }
  }, [round, isLive])
  useEffect(() => {
    const dispose = subscribe(['input'], (event) => {
      const { short_address: short, instance_number: instance, event: gesture } = (event.payload ?? {}) as InputFeedPayload
      if (event.type !== 'DaliInputEventObservedEvent' || short == null || instance == null) return
      if (gesture && CHOOSING.has(gesture)) told.current({ short, instance, gesture })
    })
    return () => {
      dispose()
      inTurn(api.stopWaitingForAKey).catch(() => undefined)
    }
  }, [])
  const again = () => setRound(round + 1)
  if (!isLive) return { waiting: { state: 'offline' }, again }
  if (failed !== null) return { waiting: { state: 'failed', why: failed }, again }
  if (until === null) return { waiting: { state: 'asking' }, again }
  const left = Math.ceil((until - now) / MS_PER_SECOND)
  return { waiting: left > 0 ? { state: 'waiting', left } : { state: 'over' }, again }
}

const HEADINGS: Record<Waiting['state'], string> = {
  offline: 'Choose the key',
  asking: 'Press the key on the wall now',
  waiting: 'Press the key on the wall now',
  failed: 'Choose the key',
  over: 'No key was pressed',
}

const focused = (node: HTMLElement | null) => node?.focus()

function WaitingText({ waiting, again }: { waiting: Waiting; again: () => void }) {
  switch (waiting.state) {
    case 'offline':
      return <span class="lost">This page has no live connection and would not hear a press. </span>
    case 'asking':
      return <>Asking the controller to wait… </>
    case 'failed':
      return <span class="lost">The controller does not wait for a press: {waiting.why} </span>
    case 'waiting':
      return <>This controller does not act on it while this page waits, {waiting.left} s more. </>
    case 'over':
      return (
        <>
          The keys on the wall switch again.{' '}
          <button class="btn sm ghost" onClick={again}>
            Wait again
          </button>{' '}
        </>
      )
  }
}

function useCells(row: InputDeviceSummary | undefined) {
  const short = row?.short_address ?? null
  return usePoll(() => (row ? readCells(row, keyReads) : Promise.resolve([])), RECONCILE_MS, [short]).data
}

function PressOrChoose({ wall, chosen, close }: { wall: WallKeys; chosen: (place: Place) => void; close: () => void }) {
  const { waiting, again } = usePressOnTheWall(chosen)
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
      <b tabIndex={-1} ref={focused}>
        {HEADINGS[waiting.state]}
      </b>
      <span class="vh" role="status">
        {HEADINGS[waiting.state]}
      </span>
      <span class="wide">
        <WaitingText waiting={waiting} again={again} />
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

interface Adding {
  leads: Led
  wall: WallKeys
  lights: Lights
  changed: () => void
  done: () => void
  close: () => void
}

function ChosenKey({ leads, place, wall, lights, changed, done, close }: Adding & { place: Place }) {
  const { short, instance, gesture } = place
  const device = wall.devices.find((one) => one.short === short)
  const cells = useCells(wall.all.find((row) => row.short_address === short))
  const choices = roomChoicesFor(gesture, true)
  const [picked, choose] = useState<RoomChoice | null>(null)
  const [asked, setWay] = useState<Way | null>(null)
  const [found, setFound] = useState<KeyRow | null>(null)
  const [why, setWhy] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const row = found ?? device?.rows.find((one) => one.instance === instance && one.gesture === gesture)
  const led = leads.verbOf(row)
  const taken = takenText(row, led !== null, lights.names) ?? (found ? 'something else' : null)
  const choice = leads.isARoom ? (picked ?? choiceToOffer(gesture, led)) : 'room'
  const verb = choice === 'room' ? (asked ?? leads.offer(led)) : verbFor(choice, undefined)
  const title = cells?.find((cell) => cell.instance === instance)?.title ?? `Button ${instance}`
  const save = async () => {
    setSaving(true)
    setWhy(null)
    try {
      const body = ledBody(leads.body(verb), row, taken !== null)
      if (await stored(api.saveKey(ADAPTER, short, instance, gesture, body))) return done()
      setWhy('The button did not confirm it.')
    } catch (e) {
      const holder = heldBy(e)
      setFound(holder)
      setWhy(holder ? null : errorMessage(e))
    }
    setSaving(false)
    changed()
  }
  return (
    <div class="panel">
      <b tabIndex={-1} ref={focused}>
        {calledBy(short, wall.nameOf(short))}, {title}, {gestureOf(gesture)[1]}
      </b>
      <fieldset class="addrow wide" disabled={saving}>
        {leads.isARoom && <Select label="Action" value={choice} choices={choices} pick={choose} />}
        {choice === 'room' && <Select label="Direction" value={wayOf(verb)} choices={leads.ways} pick={(verb) => setWay(wayOf(verb))} />}
      </fieldset>
      {taken !== null && (
        <span class="wide" role="status">
          It now does <span class="lost">{taken}</span>. The {leads.what} takes its place.
        </span>
      )}
      {led !== null && <span class="wide">It leads this {leads.what} already: {lowerFirst(leads.says(led))}.</span>}
      {row !== undefined && row.rules.length > 0 && (
        <span class="wide lost">
          {rulesText(row.rules)} in the rules start{row.rules.length === 1 ? 's' : ''} from it too: both will run.
        </span>
      )}
      {why && (
        <FieldError>Not saved: {why}</FieldError>
      )}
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

function AddKey(adding: Adding) {
  const [place, choose] = useState<Place | null>(null)
  if (place === null) return <PressOrChoose wall={adding.wall} chosen={choose} close={adding.close} />
  return <ChosenKey key={JSON.stringify(place)} place={place} {...adding} />
}

export function KeysCard({ leads, wall, lights, locked, changed }: { leads: Led; wall: WallKeys; lights: Lights; locked: boolean; changed: () => void }) {
  const [adding, setAdding] = useState(false)
  const devices = devicesInRoom(leads.keys, wall.devices, wall.nameOf, leads.says)
  const opener = useRef<HTMLButtonElement>(null)
  const close = () => {
    setAdding(false)
    opener.current?.focus()
  }
  return (
    <Card
      as="section"
      title="Keys"
      action={
        <>
          <span class="rowhint">saved at once</span>
          <button ref={opener} class="btn sm" aria-expanded={adding} disabled={locked || leads.notYet !== null || wall.all.length === 0} onClick={() => setAdding(!adding)}>
            Add key
          </button>
        </>
      }
    >
      {devices.length === 0 && !adding && (
        <div class="empty">{emptyText(leads, wall)}</div>
      )}
      {devices.map(({ short, name, keys, others }) => (
        <div class="kdev" key={short}>
          <div class="kh">
            <a href={`#/input-devices/${short}/keys`}>{name}</a>
            <Badge cls="addr">SA {pad2(short)}</Badge>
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
      {wall.unread.length > 0 && <div class="empty">{unreadText(wall.unread)}</div>}
      {adding && (
        <AddKey
          leads={leads}
          wall={wall}
          lights={lights}
          close={close}
          changed={changed}
          done={() => {
            close()
            changed()
          }}
        />
      )}
    </Card>
  )
}

export function DeviceLinks({ links }: { links: readonly DeviceLink[] }) {
  return (
    <span class="devs">
      {links.map(({ short, name, text }) => (
        <a class="dev" key={`${short} ${text}`} href={`#/input-devices/${short}/keys`}>
          {name} <span>{text}</span>
        </a>
      ))}
    </span>
  )
}

export function KeysRow({ links }: { links: readonly DeviceLink[] }) {
  return (
    <tr class="keysrow">
      <th scope="row" class="in away">
        Keys
      </th>
      <td colSpan={2}>
        <DeviceLinks links={links} />
      </td>
    </tr>
  )
}
