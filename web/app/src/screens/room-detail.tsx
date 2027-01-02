import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { Night, Room, RoomList, RoomRow, RoomRowRead } from '../api/types'
import { useConfirmTap } from '../components/ui'
import { LEVEL_MAX } from '../format'
import { usePoll } from '../hooks'
import { nav, releaseRoute } from '../router'
import { ButtonsToWrite, leaveInTheButtons } from './button-copies'
import { copiesOfRooms } from './button-copies-view'
import { ON_ITS_OWN } from './company-view'
import { Num, Select } from './key-fields'
import { asHeard, canGoByHcl, goesByHcl } from './hcl-row-view'
import { type Lights, useLights } from './key-names'
import { targetName } from './key-view'
import { useLeaveGuard } from './leave-guard'
import { NightHere, useNight } from './night-parts'
import { columnOf, litRows } from './night-view'
import { AlsoWithThisRoom, CompanyButton, CompanyRow } from './room-company'
import { FadeCard } from './room-fade'
import { ByHclText, HowItIsUsual } from './room-hcl'
import { KeysCard, useRoomKeys } from './room-keys'
import { devicesInRoom, ledRoom, silentKeys } from './room-keys-view'
import { InForce, LevelCell, LightName, Pause, ShowHeld, Strip, TableNotes, useStandby, whyRefused } from './room-parts'
import { SensorsCard } from './room-sensors'
import {
  COLUMNS,
  NAME_PROBLEMS,
  NO_EDITS,
  START_LEVEL,
  bodyOf,
  changesLights,
  moved,
  nameProblem,
  pauseText,
  rowKey,
  sentence,
  standsIn,
  stillToSave,
  withChange,
  withEdit,
  withRooms,
  withRow,
  withoutRow,
} from './rooms-view'

const OFF_ORDERS = [
  ['reversed', 'from the bottom'],
  ['same', 'from the top too'],
] as const

const DELETE_CONFIRM_MS = 10_000

const LIGHT_WIDTHS = ['92px', 'auto', '24%', '24%', '136px', '54px']

function AddLight({ room, rooms, lights, locked, add, close }: { room: Room; rooms: readonly Room[]; lights: Lights; locked: boolean; add: (row: RoomRow) => void; close: () => void }) {
  const [picked, pick] = useState('')
  const [levels, setLevels] = useState({ usual: START_LEVEL.usual, night: 0 })
  const taken = standsIn(rooms)
  const free = lights.forRooms.map((group) => ({ ...group, options: group.options.filter(({ value }) => !taken.has(rowKey(value))) }))
  const elsewhere = lights.forRooms.flatMap(({ options }) => options).filter(({ value }) => (taken.get(rowKey(value))?.id ?? room.id) !== room.id)
  const choices = free.flatMap(({ options }) => options)
  const target = choices.find(({ value }) => rowKey(value) === picked)?.value
  return (
    <fieldset class="panel" disabled={locked}>
      <select class="sel" aria-label="Light" value={picked} onChange={(e) => pick(e.currentTarget.value)}>
        <option value="">{choices.length > 0 ? 'Choose a light' : 'No light is free'}</option>
        {free
          .filter(({ options }) => options.length > 0)
          .map(({ label, options }) => (
            <optgroup key={label} label={label}>
              {options.map((option) => (
                <option key={rowKey(option.value)} value={rowKey(option.value)}>
                  {option.label}
                </option>
              ))}
            </optgroup>
          ))}
        {elsewhere.length > 0 && (
          <optgroup label="In another room">
            {elsewhere.map((option) => (
              <option key={rowKey(option.value)} disabled>
                {option.label}, in {taken.get(rowKey(option.value))?.name}
              </option>
            ))}
          </optgroup>
        )}
      </select>
      {COLUMNS.map(([column, title]) => (
        <label class="lab" key={column}>
          {title}
          <Num label={`${title}, 0 to ${LEVEL_MAX}`} value={levels[column]} min={0} max={LEVEL_MAX} change={(level) => setLevels({ ...levels, [column]: level })} />
        </label>
      ))}
      <span>0 stays off</span>
      <span class="spacer" />
      <button class="btn sm ghost" onClick={close}>
        Cancel
      </button>
      <button
        class="btn sm"
        disabled={target === undefined}
        onClick={() => {
          if (target === undefined) return
          add({ target, usual: levels.usual || null, night: levels.night || null, usual_by_hcl: false, pause_ms: null, nightlight: false, comes_on_with: ON_ITS_OWN })
          pick('')
        }}
      >
        Add
      </button>
    </fieldset>
  )
}

function UsualCell({ name, row, before, lights, isAtNight, open, toggle, change }: { name: string; row: RoomRowRead; before: RoomRowRead | undefined; lights: Lights; isAtNight: boolean; open: boolean; toggle: () => void; change: (row: Partial<RoomRow>) => void }) {
  if (goesByHcl(row)) {
    return (
      <span class="hcl">
        <ByHclText row={row} lights={lights} isAtNight={isAtNight} isDraft={before?.usual_by_hcl !== true || before.usual !== row.usual} />
        <button class="off0" aria-expanded={open} aria-label={`${name}, usual: by HCL, change`} onClick={toggle}>
          change
        </button>
      </span>
    )
  }
  return (
    <>
      <LevelCell light={name} column="usual" value={row.usual} held={before?.usual} disabled={false} change={(usual) => change({ usual })} />
      {canGoByHcl(row, before) && (
        <button class={`off0 co${before?.usual_by_hcl ? ' draft' : ''}`} aria-expanded={open} aria-label={`${name}, usual: a number, change`} onClick={toggle}>
          or by HCL
        </button>
      )}
    </>
  )
}

function LightRow({ room, held, index, rooms, lights, isAtNight, change }: { room: Room; held: Room; index: number; rooms: readonly Room[]; lights: Lights; isAtNight: boolean; change: (room: Room) => void }) {
  const row: RoomRowRead = room.rows[index]
  const last = index === room.rows.length - 1
  const name = targetName(row.target, lights.names)
  const before = held.rows.find((one) => rowKey(one.target) === rowKey(row.target))
  const [open, setOpen] = useState(false)
  const [isUsualOpen, setUsualOpen] = useState(false)
  const put = (next: Partial<RoomRow>) => change(withChange(room, row.target, next))
  return (
    <>
      <tr>
        <td class="o">
          <span class="ord">
            <button class="btn sm ghost" aria-label={`Move ${name} up`} disabled={index === 0} onClick={() => change(moved(room, index, -1))}>
              ↑
            </button>
            <button class="btn sm ghost" aria-label={`Move ${name} down`} disabled={last} onClick={() => change(moved(room, index, 1))}>
              ↓
            </button>
          </span>
        </td>
        <th scope="row">
          <LightName row={row} rooms={rooms} lights={lights} />
          <CompanyButton name={name} row={row} lights={lights} open={open} toggle={() => setOpen(!open)} />
        </th>
        <td data-c="Usual">
          <UsualCell name={name} row={row} before={before} lights={lights} isAtNight={isAtNight} open={isUsualOpen} toggle={() => setUsualOpen(!isUsualOpen)} change={put} />
        </td>
        <td data-c="Night">
          <LevelCell light={name} column="night" value={row.night} held={before?.night} disabled={false} change={(night) => put({ night })} />
        </td>
        <td data-c="Pause to the next">
          {!last && (
            <span class="pz">
              <Pause
                label={`Pause between ${name} and the next light, seconds; empty is the common one`}
                value={row.pause_ms}
                placeholder={pauseText(room.pause_ms)}
                change={(pause_ms) => put({ pause_ms })}
              />
              <span class="unit">s</span>
            </span>
          )}
        </td>
        <td class="last">
          <button class="x" aria-label={`Take ${name} out of the room`} onClick={() => change(withoutRow(room, row.target))}>
            ×
          </button>
        </td>
      </tr>
      {isUsualOpen && canGoByHcl(row, before) && <HowItIsUsual name={name} row={row} change={put} />}
      {open && <CompanyRow room={room} row={row} rooms={rooms} lights={lights} change={(comes_on_with) => put({ comes_on_with })} />}
    </>
  )
}

function LightsCard({ room, held, list, night, lights, locked, change }: { room: Room; held: Room; list: RoomList; night: Night | null; lights: Lights; locked: boolean; change: (room: Room) => void }) {
  const [adding, setAdding] = useState(false)
  const rooms = list.rooms.map((one) => (one.id === room.id ? room : one))
  const empty = room.rows.length === 0
  const inForce = night && columnOf(night, room.id)
  return (
    <section class="card">
      <header>
        <h3>Lights</h3>
        <span class="spacer" />
        {!empty && (
          <>
            <label class="lab">
              Pause between lights
              <Pause label="Pause between lights, seconds" value={room.pause_ms} disabled={locked} change={(pause_ms) => change({ ...room, pause_ms: pause_ms ?? 0 })} />s
            </label>
            <label class="lab">
              On from the top, off
              <Select label="Order of switching off" value={room.off_order} choices={OFF_ORDERS} disabled={locked} pick={(off_order) => change({ ...room, off_order })} />
            </label>
            <button class="btn sm" aria-expanded={adding} disabled={locked} onClick={() => setAdding(!adding)}>
              Add light
            </button>
          </>
        )}
      </header>
      {empty && !adding && (
        <div class="empty">
          <b>No lights yet</b>
          Add a lamp, a DALI group or a cluster channel, and say how bright it comes on.
          {held.keys.length > 0 && ' Its keys do nothing until then.'}
          <br />
          <button class="btn primary" disabled={locked} onClick={() => setAdding(true)}>
            Add light
          </button>
        </div>
      )}
      {!empty && (
        <fieldset class="rtw" disabled={locked}>
          <table class="rt">
            <colgroup>
              {LIGHT_WIDTHS.map((width, index) => (
                <col key={index} style={{ width }} />
              ))}
            </colgroup>
            <thead>
              <tr>
                <th scope="col">
                  Order
                </th>
                <th scope="col">Light</th>
                {COLUMNS.map(([column, title]) => (
                  <th scope="col" key={column}>
                    {title} {inForce === column && <InForce title={title} />}
                  </th>
                ))}
                <th scope="col">
                  Pause to next
                </th>
                <th scope="col">
                  <span class="vh">Take out</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {room.rows.map((row, index) => (
                <LightRow key={rowKey(row.target)} room={room} held={held} index={index} rooms={rooms} lights={lights} isAtNight={inForce === 'night'} change={change} />
              ))}
            </tbody>
          </table>
        </fieldset>
      )}
      <AlsoWithThisRoom room={room.id} rooms={rooms} lights={lights} />
      {adding && <AddLight room={room} rooms={rooms} lights={lights} locked={locked} add={(row) => change(withRow(room, row))} close={() => setAdding(false)} />}
    </section>
  )
}

function roomSays(room: Room, night: Night | null, lights: Lights): string {
  if (room.rows.length === 0) return 'no lights'
  const lit = litRows(room, lights.isLit).length
  const now = night === null ? [] : [columnOf(night, room.id) === 'night' ? 'night' : 'usual light']
  return [...now, ...(lit > 0 ? [`${lit} lit`] : [])].join(', ')
}

export function RoomScreen({ id }: { id: number }) {
  const { data, error, publish, reload } = usePoll(api.rooms)
  const lights = useLights()
  const wall = useRoomKeys()
  const night = useNight()
  const standby = useStandby()
  const [edits, setEdits] = useState(NO_EDITS)
  const [why, setWhy] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [confirming, tap] = useConfirmTap<'delete'>(DELETE_CONFIRM_MS)
  const drop = () => {
    setEdits(NO_EDITS)
    setWhy(null)
    void reload()
  }
  useEffect(() => {
    const left = stillToSave(edits, data?.rooms ?? [])
    if (left === edits) return
    setEdits(left)
    setWhy(null)
  }, [data])
  const [, leaveBar] = useLeaveGuard(edits.size > 0 ? 'The room' : null, drop)
  const polled = data?.rooms.find((room) => room.id === id)
  const edit = edits.get(id)
  const held = edit?.base ?? polled
  const room = edit ? asHeard(edit.room, polled) : polled
  if (!data || !room || !held) {
    return (
      <div class="rooms">
        <div class="crumbs">
          <a href="#/rooms">Rooms</a>
        </div>
        <TableNotes list={data} standby={standby} />
        {data?.diagnostic !== 'unreadable' && (
          <div class="card empty">{data ? 'There is no such room.' : error ? `The rooms could not be read: ${error}` : 'Reading the room…'}</div>
        )}
      </div>
    )
  }
  const locked = standby || busy || data.diagnostic === 'unreadable'
  const problem = nameProblem(room.name, data.rooms, id)
  const change = (next: Room) => setEdits((now) => withEdit(now, held, next))
  const attempt = async (act: () => Promise<void>) => {
    setBusy(true)
    setWhy(null)
    try {
      await act()
    } catch (e) {
      setWhy(whyRefused(e, room, data.rooms, lights.names))
      void reload()
    }
    setBusy(false)
  }
  const reread = () => Promise.all([reload(), wall.reload()])
  const save = () =>
    attempt(async () => {
      const saved = await api.saveRoom(id, bodyOf(room, held.revision))
      publish(withRooms(data, [saved]))
      setEdits(NO_EDITS)
    })
  const remove = () =>
    attempt(async () => {
      const { keys } = await api.deleteRoom(id, held.revision)
      leaveInTheButtons(keys)
      releaseRoute()
      nav('/rooms')
    })
  const silent = confirming === 'delete' ? silentKeys(devicesInRoom(held.keys, wall.devices, wall.nameOf)) : null
  return (
    <div class="rooms">
      <div class="crumbs">
        <a href="#/rooms">Rooms</a> / {held.name}
      </div>
      <div class="head">
        <input
          class={`h1-edit${room.name === held.name ? '' : ' dirty'}`}
          value={room.name}
          disabled={locked}
          aria-label="Name of the room"
          aria-invalid={problem !== null}
          onInput={(e) => change({ ...room, name: e.currentTarget.value })}
        />
        {problem && <span class="lost">{NAME_PROBLEMS[problem]}</span>}
        <span class="sub">{roomSays(room, night.data, lights)}</span>
        <span class="spacer" />
        {why && <span class="lost">Not saved</span>}
        <button class={`btn ${confirming === 'delete' ? 'sure' : 'ghost'}`} disabled={locked} onClick={() => tap('delete', () => void remove())}>
          {confirming === 'delete' ? 'Sure?' : 'Delete room'}
        </button>
        <button class="btn ghost" disabled={!edit || busy} onClick={drop}>
          Cancel
        </button>
        <button class="btn primary" disabled={!edit || locked || problem !== null} onClick={() => void save()}>
          Save
        </button>
      </div>
      <TableNotes list={data} standby={standby} />
      <ButtonsToWrite place={`room ${id}`} copies={copiesOfRooms([polled ?? held])} wall={wall} locked={locked} changed={reread} />
      {silent && (
        <Strip title={silent.title}>
          <span>
            {silent.text}. The buttons on the wall forget the room when they are written. The lamps stay as they are now.
          </span>
        </Strip>
      )}
      {why && (
        <Strip title={edit ? 'Not saved' : 'Not done'} error>
          <span>{sentence(why)}</span>
          <span class="spacer" />
          {edit && <ShowHeld show={drop} />}
        </Strip>
      )}
      <LightsCard room={room} held={held} list={data} night={night.data} lights={lights} locked={locked} change={change} />
      <p class="hint">The order and the pauses are for a key. A sensor, a rule and “Good night” change the room in one step.</p>
      <div class="cols even">
        <div class="stack">
          <KeysCard leads={ledRoom(polled ?? held)} wall={wall} lights={lights} locked={locked} changed={() => void reread()} />
          <SensorsCard room={room} held={held} heard={(polled ?? held).sensors} wall={wall} locked={locked} isLeft={night.data?.everybody_left ?? false} change={change} />
        </div>
        <div class="stack">
          <FadeCard key={id} room={polled ?? held} lights={lights} locked={locked} unsaved={changesLights(held, room)} />
          {night.data && (
            <NightHere room={room} held={held} keys={(polled ?? held).keys} rooms={data.rooms} night={night.data} lights={lights} wall={wall} locked={locked} change={change} turned={night.publish} />
          )}
          {!night.data && night.error && <div class="card empty">The night could not be read: {night.error}</div>}
        </div>
      </div>
      {leaveBar}
    </div>
  )
}
