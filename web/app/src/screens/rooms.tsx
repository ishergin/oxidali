import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { Room } from '../api/types'
import { usePoll } from '../hooks'
import { nav } from '../router'
import { type Lights, useLights } from './key-names'
import { type KeyNames, targetName } from './key-view'
import { useLeaveGuard } from './leave-guard'
import { KeysRow, useRoomKeys } from './room-keys'
import { type DeviceLink, devicesInRoom, linksInNoRoom, linksInRoom } from './room-keys-view'
import { LevelCell, LightName, ShowHeld, Strip, TableNotes, useStandby, whyRefused } from './room-parts'
import {
  COLUMNS,
  type Edits,
  NAME_PROBLEMS,
  NO_EDITS,
  nameProblem,
  nothingAtNight,
  rowKey,
  saveEach,
  stillToSave,
  withChange,
  withEdit,
  withRooms,
  without,
} from './rooms-view'

const TABLE_WIDTHS = ['32%', '34%', '34%']

interface Unsaved {
  room: Room
  why: string
}

function NoMoreRooms({ most, close }: { most: number; close: () => void }) {
  return (
    <Strip title={`${most} rooms is all the controller keeps`} error>
      <span>Delete one, or put the lights into a room there is.</span>
      <span class="spacer" />
      <button class="btn sm ghost" onClick={close}>
        Close
      </button>
    </Strip>
  )
}

function NewRoom({ rooms, names, added, close }: { rooms: readonly Room[]; names: KeyNames; added: (room: Room) => void; close: () => void }) {
  const [name, setName] = useState('')
  const [why, setWhy] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const field = useRef<HTMLInputElement>(null)
  useEffect(() => field.current?.focus(), [])
  const problem = nameProblem(name, rooms, null)
  const said = problem === null ? why : name === '' ? null : NAME_PROBLEMS[problem]
  const add = async () => {
    setBusy(true)
    try {
      added(await api.addRoom(name.trim()))
    } catch (e) {
      setWhy(whyRefused(e, null, rooms, names))
      setBusy(false)
    }
  }
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        if (problem === null && !busy) void add()
      }}
    >
      <Strip title="New room">
        <input
          class="num name"
          ref={field}
          value={name}
          aria-label="Name of the room"
          aria-invalid={said !== null}
          onInput={(e) => {
            setName(e.currentTarget.value)
            setWhy(null)
          }}
        />
        {said && <span class="lost">{said}</span>}
        <span class="spacer" />
        <button type="button" class="btn sm ghost" onClick={close}>
          Cancel
        </button>
        <button type="submit" class="btn sm primary" disabled={problem !== null || busy}>
          Add
        </button>
      </Strip>
    </form>
  )
}

function RoomRows({
  room,
  held,
  rooms,
  lights,
  keys,
  refused,
  disabled,
  change,
}: {
  room: Room
  held: Room
  rooms: readonly Room[]
  lights: Lights
  keys: readonly DeviceLink[]
  refused: boolean
  disabled: boolean
  change: (room: Room) => void
}) {
  const before = new Map(held.rows.map((row) => [rowKey(row.target), row]))
  return (
    <tbody>
      <tr class="rr">
        <th scope="rowgroup" colSpan={2}>
          <a href={`#/rooms/${room.id}`}>{room.name}</a> {refused && <span class="away lost">not saved</span>}
          {!refused && nothingAtNight(room) && <span class="away">nothing at night</span>}
          {room.rows.length === 0 && <span class="away">no lights yet</span>}
        </th>
        <td>
          <a class="btn sm" href={`#/rooms/${room.id}`} aria-label={`Edit ${room.name}`}>
            Edit
          </a>
        </td>
      </tr>
      {room.rows.map((row) => (
        <tr key={rowKey(row.target)}>
          <th scope="row" class="in">
            <LightName row={row} rooms={rooms} lights={lights} />
          </th>
          {COLUMNS.map(([column, title]) => (
            <td data-c={title} key={column}>
              <LevelCell
                light={`${room.name}, ${targetName(row.target, lights.names)}`}
                column={column}
                value={row[column]}
                held={before.get(rowKey(row.target))?.[column]}
                disabled={disabled}
                change={(level) => change(withChange(room, row.target, { [column]: level }))}
              />
            </td>
          ))}
        </tr>
      ))}
      {keys.length > 0 && <KeysRow links={keys} />}
    </tbody>
  )
}

function InNoRoom({ links }: { links: readonly DeviceLink[] }) {
  return (
    <tbody>
      <tr class="rr">
        <th scope="rowgroup">In no room</th>
        <td colSpan={2} class="away">
          keys that do something else
        </td>
      </tr>
      <KeysRow links={links} />
    </tbody>
  )
}

function NoRooms({ disabled, add }: { disabled: boolean; add: () => void }) {
  return (
    <div class="card empty">
      <b>No rooms yet</b>
      A room keeps two brightnesses for each of its lights: the usual one and the one for the night.
      <br />It starts with its name; the lights are added on its page.
      <br />
      <button class="btn primary" disabled={disabled} onClick={add}>
        Add room
      </button>
    </div>
  )
}

function NotSaved({ unsaved, tried, again, show }: { unsaved: readonly Unsaved[]; tried: number; again: () => void; show: (id: number) => void }) {
  return (
    <Strip title={`${unsaved.length} of ${tried} ${tried === 1 ? 'room' : 'rooms'} not saved`} error>
      <span>
        {unsaved.map(({ room, why }) => (
          <span class="rowhint" key={room.id}>
            {room.name}: {why} <ShowHeld show={() => show(room.id)} />
          </span>
        ))}
      </span>
      <span class="spacer" />
      <button class="btn sm" onClick={again}>
        Save again
      </button>
    </Strip>
  )
}

export function RoomsScreen() {
  const { data, error, publish, reload } = usePoll(api.rooms)
  const lights = useLights()
  const wall = useRoomKeys()
  const standby = useStandby()
  const [edits, setEdits] = useState<Edits>(NO_EDITS)
  const [outcome, setOutcome] = useState<{ tried: number; unsaved: Unsaved[] } | null>(null)
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState(false)
  const dropped = useRef(false)
  const drop = () => {
    dropped.current = true
    setEdits(NO_EDITS)
    setOutcome(null)
    void reload()
  }
  const [, leaveBar] = useLeaveGuard(edits.size > 0 ? 'The table' : null, drop)
  useEffect(() => {
    if (data) setEdits((now) => stillToSave(now, data.rooms))
  }, [data])
  const rooms = data?.rooms ?? []
  const unsaved = outcome?.unsaved.filter(({ room }) => edits.has(room.id)) ?? []
  const locked = standby || busy || data?.diagnostic === 'unreadable'
  const free = linksInNoRoom(wall.devices, lights.names)

  const added = (room: Room) => {
    if (edits.size === 0) return nav(`/rooms/${room.id}`)
    if (data) publish({ ...data, rooms: [...data.rooms, room].sort((a, b) => a.id - b.id) })
    setAdding(false)
  }

  const save = async () => {
    if (!data) return
    setBusy(true)
    dropped.current = false
    const { rooms: saved, refused } = await saveEach(edits, api.saveRoom, () => dropped.current)
    const list = withRooms(data, saved)
    publish(list)
    setEdits((now) => saved.reduce((left, { id }) => without(left, id), now))
    const failed = refused.map(({ room, why }) => ({ room, why: whyRefused(why, room, list.rooms, lights.names) }))
    setOutcome(failed.length > 0 ? { tried: edits.size, unsaved: failed } : null)
    setBusy(false)
    void reload()
  }

  return (
    <div class="rooms">
      <div class="head">
        <h1>Rooms</h1>
        <span class="spacer" />
        {unsaved.length > 0 && <span class="lost">Not saved</span>}
        <button class="btn" disabled={locked || adding || !data} onClick={() => setAdding(true)}>
          Add room
        </button>
        <button class="btn ghost" disabled={edits.size === 0 || busy} onClick={drop}>
          Cancel
        </button>
        <button class="btn primary" disabled={edits.size === 0 || locked} onClick={() => void save()}>
          Save
        </button>
      </div>
      <TableNotes list={data} standby={standby} />
      {adding && data && rooms.length >= data.limits.rooms && <NoMoreRooms most={data.limits.rooms} close={() => setAdding(false)} />}
      {adding && data && rooms.length < data.limits.rooms && <NewRoom rooms={rooms} names={lights.names} added={added} close={() => setAdding(false)} />}
      {unsaved.length > 0 && outcome && <NotSaved unsaved={unsaved} tried={outcome.tried} again={() => void save()} show={(id) => setEdits((now) => without(now, id))} />}
      {!data && <div class="card empty">{error ? `The rooms could not be read: ${error}` : 'Reading the rooms…'}</div>}
      {data && rooms.length === 0 && data.diagnostic !== 'unreadable' && <NoRooms disabled={locked} add={() => setAdding(true)} />}
      {rooms.length > 0 && (
        <div class="card rtw">
          <table class="rt">
            <colgroup>
              {TABLE_WIDTHS.map((width, index) => (
                <col key={index} style={{ width }} />
              ))}
            </colgroup>
            <thead>
              <tr>
                <th scope="col">Light</th>
                {COLUMNS.map(([column, title]) => (
                  <th scope="col" key={column}>
                    {title}
                  </th>
                ))}
              </tr>
            </thead>
            {rooms.map((held) => (
              <RoomRows
                key={held.id}
                room={edits.get(held.id)?.room ?? held}
                held={edits.get(held.id)?.base ?? held}
                rooms={rooms}
                lights={lights}
                keys={linksInRoom(devicesInRoom(held.keys, wall.devices, wall.nameOf))}
                refused={unsaved.some(({ room }) => room.id === held.id)}
                disabled={locked}
                change={(room) => setEdits((now) => withEdit(now, held, room))}
              />
            ))}
            {free.length > 0 && <InNoRoom links={free} />}
          </table>
        </div>
      )}
      <p class="hint">
        A light is a lamp, a DALI group or a cluster channel, and it stands in one room. Colour comes from <a href="#/hcl">HCL schedules</a>. A key,
        a rule and a lamp switched on without a level take the “night” column while it is night in the room, and the “usual” one otherwise.
      </p>
      {leaveBar}
    </div>
  )
}
