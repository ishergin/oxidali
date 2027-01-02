import { useEffect, useRef, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { Night, Room } from '../api/types'
import { Loaded } from '../components/loaded'
import { FieldError, Notice } from '../components/notice'
import { SaveActions } from '../components/save-bar'
import { doorsOf } from '../components/save-view'
import { usePoll } from '../hooks'
import { nav } from '../router'
import { ButtonsToClear, ButtonsToWrite } from './button-copies'
import { copiesOfRooms } from './button-copies-view'
import { type Lights, useLights } from './key-names'
import { companyText, isOrdinary } from './company-view'
import { asHeard, goesByHcl } from './hcl-row-view'
import { type KeyNames, targetName } from './key-view'
import { useLeaveGuard } from './leave-guard'
import { NightPanel, NightSettingsCard, NightUnread, useNight } from './night-parts'
import { type SettingsEdit, columnInForce, columnOf, nightNote, settingsToSave, withSettings } from './night-view'
import { KeysRow, useRoomKeys } from './room-keys'
import { type DeviceLink, devicesInRoom, linksInNoRoom, linksInRoom } from './room-keys-view'
import { ByHclText } from './room-hcl'
import { InForce, LevelCell, LightName, RoomTabs, ShowHeld, Strip, TableNotes, useStandby, whyRefused } from './room-parts'
import { SensorsRow } from './room-sensors'
import {
  COLUMNS,
  type Edits,
  NAME_PROBLEMS,
  NO_EDITS,
  isTableEdited,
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
import { type SensorLink, sensorLinks } from './sensors-view'

const TABLE_WIDTHS = ['32%', '34%', '34%']

const THE_NIGHT = 'the night'

interface Unsaved {
  id: number | typeof THE_NIGHT
  name: string
  why: string
}

function NoMoreRooms({ most, close }: { most: number; close: () => void }) {
  return (
    <Notice
      tone="error"
      title={`${most} rooms is all the controller keeps.`}
      action={
        <button class="btn sm ghost" onClick={close}>
          Close
        </button>
      }
    >
      Delete one, or put the lights into a room there is.
    </Notice>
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
          class="txt"
          ref={field}
          value={name}
          aria-label="Name of the room"
          aria-invalid={said !== null}
          onInput={(e) => {
            setName(e.currentTarget.value)
            setWhy(null)
          }}
        />
        {said && <FieldError>{said}</FieldError>}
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
  sensors,
  night,
  refused,
  disabled,
  change,
}: {
  room: Room
  held: Room
  rooms: readonly Room[]
  lights: Lights
  keys: readonly DeviceLink[]
  sensors: readonly SensorLink[]
  night: Night | null
  refused: boolean
  disabled: boolean
  change: (room: Room) => void
}) {
  const before = new Map(held.rows.map((row) => [rowKey(row.target), row]))
  const note = nightNote(room, rooms)
  const inForce = night && columnOf(night, room.id)
  const isAtNight = inForce === 'night'
  return (
    <tbody>
      <tr class="rr">
        <th scope="rowgroup">
          <a href={`#/rooms/${room.id}`}>{room.name}</a> {refused && <span class="away lost">not saved</span>}
          {!refused && note && <span class="away">{note}</span>}
          {!refused && nothingAtNight(room) && <span class="away">nothing at night</span>}
          {room.rows.length === 0 && <span class="away">no lights yet</span>}
        </th>
        <td>{inForce === 'usual' && <InForce title="Usual" />}</td>
        <td>
          <span class="edit">
            {inForce === 'night' && <InForce title="Night" />}
            <span class="spacer" />
            <a class="btn sm" href={`#/rooms/${room.id}`} aria-label={`Edit ${room.name}`}>
              Edit
            </a>
          </span>
        </td>
      </tr>
      {room.rows.map((row) => (
        <tr key={rowKey(row.target)}>
          <th scope="row" class="in">
            <LightName row={row} rooms={rooms} lights={lights} />
            {!isOrdinary(row.comes_on_with) && <span class="rowhint">comes on {companyText(row.comes_on_with, lights.names)}</span>}
          </th>
          {COLUMNS.map(([column, title]) => (
            <td data-c={title} key={column}>
              {column === 'usual' && goesByHcl(row) ? (
                <span class="hcl">
                  <ByHclText row={row} lights={lights} isAtNight={isAtNight} isDraft={false} />
                </span>
              ) : (
                <LevelCell
                  light={`${room.name}, ${targetName(row.target, lights.names)}`}
                  column={column}
                  value={row[column]}
                  held={before.get(rowKey(row.target))?.[column]}
                  disabled={disabled}
                  change={(level) => change(withChange(room, row.target, { [column]: level }))}
                />
              )}
            </td>
          ))}
        </tr>
      ))}
      {keys.length > 0 && <KeysRow links={keys} />}
      {sensors.length > 0 && <SensorsRow room={room.id} links={sensors} />}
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
    <div class="empty">
      <strong>No rooms yet</strong>
      A room keeps two brightnesses for each of its lights: the usual one and the one for the night.
      <br />It starts with its name; the lights are added on its page.
      <br />
      <button class="btn primary" disabled={disabled} onClick={add}>
        Add room
      </button>
    </div>
  )
}

interface Outcome {
  rooms: number
  night: boolean
  unsaved: Unsaved[]
}

function triedText({ rooms, night }: Outcome): string {
  if (night) return rooms === 0 ? 'The night' : `${rooms + 1} changes`
  return `${rooms} ${rooms === 1 ? 'room' : 'rooms'}`
}

function NotSaved({ unsaved, outcome, again, show }: { unsaved: readonly Unsaved[]; outcome: Outcome; again: () => void; show: (id: Unsaved['id']) => void }) {
  const tried = triedText(outcome)
  return (
    <Notice
      tone="error"
      title={outcome.night && outcome.rooms === 0 ? `${tried} not saved.` : `${unsaved.length} of ${tried} not saved.`}
      action={
        <button class="btn sm" onClick={again}>
          Save again
        </button>
      }
    >
      {unsaved.map(({ id, name, why }) => (
        <span class="rowhint" key={id}>
          {name}: {why} <ShowHeld show={() => show(id)} />
        </span>
      ))}
    </Notice>
  )
}

export function RoomsScreen() {
  const { data, error, publish, reload } = usePoll(api.rooms)
  const lights = useLights()
  const wall = useRoomKeys()
  const night = useNight()
  const standby = useStandby()
  const [edits, setEdits] = useState<Edits>(NO_EDITS)
  const [hours, setHours] = useState<SettingsEdit | null>(null)
  const [outcome, setOutcome] = useState<Outcome | null>(null)
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState(false)
  const dropped = useRef(false)
  const drop = () => {
    dropped.current = true
    setEdits(NO_EDITS)
    setHours(null)
    setOutcome(null)
    void reload()
    void night.reload()
  }
  const isEdited = isTableEdited(edits, hours)
  const [, leaveBar] = useLeaveGuard(isEdited ? 'The table' : null, drop)
  useEffect(() => {
    if (data) setEdits((now) => stillToSave(now, data.rooms))
  }, [data])
  useEffect(() => {
    const held = night.data?.settings
    if (held) setHours((now) => settingsToSave(now, held))
  }, [night.data])
  const rooms = data?.rooms ?? []
  const unsaved = outcome?.unsaved.filter(({ id }) => (id === THE_NIGHT ? hours !== null : edits.has(id))) ?? []
  const locked = standby || busy || data?.diagnostic === 'unreadable'
  const free = linksInNoRoom(wall.devices, lights.names)
  const reread = () => Promise.all([reload(), wall.reload()])

  const added = (room: Room) => {
    if (!isEdited) return nav(`/rooms/${room.id}`)
    if (data) publish({ ...data, rooms: [...data.rooms, room].sort((a, b) => a.id - b.id) })
    setAdding(false)
  }

  const saveHours = async (all: readonly Room[]): Promise<string | null> => {
    if (hours === null) return null
    try {
      night.publish(await api.saveNight({ ...hours.draft, revision: hours.base.revision }))
      setHours(null)
      return null
    } catch (e) {
      return whyRefused(e, null, all, lights.names)
    }
  }

  const save = async () => {
    if (!data) return
    setBusy(true)
    dropped.current = false
    const { rooms: saved, refused } = await saveEach(edits, api.saveRoom, () => dropped.current)
    const list = withRooms(data, saved)
    publish(list)
    setEdits((now) => saved.reduce((left, { id }) => without(left, id), now))
    const failed: Unsaved[] = refused.map(({ room, why }) => ({ id: room.id, name: room.name, why: whyRefused(why, room, list.rooms, lights.names) }))
    const why = dropped.current ? null : await saveHours(list.rooms)
    if (why !== null) failed.unshift({ id: THE_NIGHT, name: 'the hours of the night', why })
    setOutcome(failed.length > 0 ? { rooms: edits.size, night: hours !== null, unsaved: failed } : null)
    setBusy(false)
    void reload()
    void night.reload()
  }

  const show = (id: Unsaved['id']) => (id === THE_NIGHT ? setHours(null) : setEdits((now) => without(now, id)))
  const inForce = columnInForce(night.data, rooms)

  return (
    <div class="rooms">
      <div class="head">
        <h1>Rooms</h1>
        <span class="spacer" />
        {unsaved.length > 0 && <span class="lost">Not saved</span>}
        <button class="btn" disabled={locked || adding || !data} onClick={() => setAdding(true)}>
          Add room
        </button>
        <SaveActions busy={busy} {...doorsOf(isEdited, locked)} discard={drop} save={() => void save()} />
      </div>
      <RoomTabs active="rooms" />
      <TableNotes list={data} standby={standby} />
      <ButtonsToWrite place="every room" copies={copiesOfRooms(rooms)} wall={wall} locked={locked} changed={reread} />
      <ButtonsToClear wall={wall} locked={locked} changed={reread} />
      {adding && data && rooms.length >= data.limits.rooms && <NoMoreRooms most={data.limits.rooms} close={() => setAdding(false)} />}
      {adding && data && rooms.length < data.limits.rooms && <NewRoom rooms={rooms} names={lights.names} added={added} close={() => setAdding(false)} />}
      {unsaved.length > 0 && outcome && <NotSaved unsaved={unsaved} outcome={outcome} again={() => void save()} show={show} />}
      {!data && <Loaded what="the rooms" data={data} error={error} />}
      {data && rooms.length === 0 && data.diagnostic !== 'unreadable' && <NoRooms disabled={locked} add={() => setAdding(true)} />}
      {rooms.length > 0 && (
        <div class="cols nightly">
          {night.data && <NightPanel night={night.data} rooms={rooms} lights={lights} wall={wall} locked={locked} turned={night.publish} />}
          {!night.data && night.error && <NightUnread error={night.error} />}
          <div class="lights">
            <div class="table-wrap">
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
                        {title} {inForce === column && <InForce title={title} />}
                      </th>
                    ))}
                  </tr>
                </thead>
                {rooms.map((held) => (
                  <RoomRows
                    key={held.id}
                    room={asHeard(edits.get(held.id)?.room ?? held, held)}
                    held={edits.get(held.id)?.base ?? held}
                    rooms={rooms}
                    lights={lights}
                    keys={linksInRoom(devicesInRoom(held.keys, wall.devices, wall.nameOf))}
                    sensors={sensorLinks(held, wall.nameOf)}
                    night={inForce === null ? night.data : null}
                    refused={unsaved.some(({ id }) => id === held.id)}
                    disabled={locked}
                    change={(room) => setEdits((now) => withEdit(now, held, room))}
                  />
                ))}
                {free.length > 0 && <InNoRoom links={free} />}
              </table>
            </div>
            <p class="hint">
              A light is a lamp, a DALI group or a cluster channel, and it stands in one room. Colour comes from <a href="#/hcl">HCL schedules</a>. A key,
              a sensor, a rule and a lamp switched on without a level take the “night” column while it is night in the room, and the “usual” one otherwise.
            </p>
          </div>
          {night.data && (
            <NightSettingsCard
              night={night.data}
              settings={hours?.draft ?? night.data.settings}
              wall={wall}
              locked={locked}
              change={(part) => night.data && setHours(withSettings(hours, night.data.settings, part))}
            />
          )}
        </div>
      )}
      {leaveBar}
    </div>
  )
}
