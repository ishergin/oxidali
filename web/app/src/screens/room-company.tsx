import { useState } from 'preact/hooks'

import type { ComesOnWith, Room, RoomRowRead } from '../api/types'
import { LINE_WIDTH, MOST_OTHERS, WHEN, companyText, howItsRoomLeads, ledFrom, neverComesOn, sourceKey, sourceKind, sourceName, troubleOf, whatCanLead, withLink, withTime, withoutLink } from './company-view'
import { OptionGroups, Select } from './key-fields'
import type { Lights } from './key-names'
import { targetName } from './key-view'

const HOW_IT_FOLLOWS =
  'It comes on when one of them does, as bright as the table says, and goes out with the last of them. If a sensor put that one out, or it counts only at night, this light stays for 10 minutes more. Put out by hand, it stays dark until one of them comes on again, and for 10 minutes no sensor of theirs brings it back.'

export function CompanyButton({ name, row, lights, open, toggle }: { name: string; row: RoomRowRead; lights: Lights; open: boolean; toggle: () => void }) {
  const text = companyText(row.comes_on_with, lights.names)
  return (
    <button class="off0 co" aria-expanded={open} aria-label={`${name} comes on ${text}, change`} onClick={toggle}>
      {text}
    </button>
  )
}

function AddSource({ room, row, rooms, lights, add }: { room: Room; row: RoomRowRead; rooms: readonly Room[]; lights: Lights; add: (company: ComesOnWith) => void }) {
  const [picked, pick] = useState('')
  const groups = whatCanLead(room, row, rooms, lights.forRooms)
  const source = groups.flatMap(({ options }) => options).find(({ value }) => JSON.stringify(value) === picked)?.value
  if (row.comes_on_with.others.length >= MOST_OTHERS) return <span class="rowhint">{MOST_OTHERS} others is all a light comes on with</span>
  return (
    <span class="addrow">
      <select class="sel" aria-label="Another room, lamp, group or channel" value={picked} onChange={(e) => pick(e.currentTarget.value)}>
        <option value="">Choose a room or a light</option>
        <OptionGroups groups={groups} />
      </select>
      <button
        class="btn sm"
        disabled={source === undefined}
        onClick={() => {
          if (source === undefined) return
          add(withLink(row, source))
          pick('')
        }}
      >
        Add
      </button>
    </span>
  )
}

export function CompanyRow({ room, row, rooms, lights, change }: { room: Room; row: RoomRowRead; rooms: readonly Room[]; lights: Lights; change: (company: ComesOnWith) => void }) {
  const { own, others } = row.comes_on_with
  const name = targetName(row.target, lights.names)
  const never = neverComesOn(row)
  return (
    <tr class="corow">
      <td colSpan={LINE_WIDTH}>
        <fieldset class="panel" aria-label={`What ${name} comes on with`}>
          <b class="wide">{name} comes on with</b>
          <label class="lab wide">
            <input type="checkbox" checked={own} onChange={(e) => change({ ...row.comes_on_with, own: e.currentTarget.checked })} />
            {room.name || 'this room'}, its own room
            <span class="how">{howItsRoomLeads(row)}</span>
          </label>
          {others.map((link) => {
            const source = sourceName(link.source, lights.names)
            const trouble = troubleOf(link)
            return (
              <span class="addrow wide" key={sourceKey(link.source)}>
                <span class="sname">{source}</span>
                <span class="badge">{sourceKind(link.source)}</span>
                <Select label={`${source}: when`} value={link.when} choices={WHEN} pick={(when) => change(withTime(row, link.source, when))} />
                {trouble && <span class="lost">{trouble}</span>}
                <span class="spacer" />
                <button class="x" aria-label={`${name} no longer comes on with ${source}`} onClick={() => change(withoutLink(row, link.source))}>
                  ×
                </button>
              </span>
            )
          })}
          <AddSource room={room} row={row} rooms={rooms} lights={lights} add={change} />
          {never && <span class="wide lost">{never}</span>}
          {others.length > 0 && <span class="wide how">{HOW_IT_FOLLOWS}</span>}
        </fieldset>
      </td>
    </tr>
  )
}

export function AlsoWithThisRoom({ room, rooms, lights }: { room: number; rooms: readonly Room[]; lights: Lights }) {
  const led = ledFrom(room, rooms)
  if (led.length === 0) return null
  return (
    <div class="foot">
      <span>
        Also with this room:{' '}
        {led.map(({ room: other, target, when }, at) => (
          <span key={sourceKey(target)}>
            {at > 0 && ', '}
            {targetName(target, lights.names)} in <a href={`#/rooms/${other.id}`}>{other.name}</a>
            {when === 'at_night' && ' at night'}
            {when === 'after_sunset' && ' after sunset'}
          </span>
        ))}
        .
      </span>
    </div>
  )
}
