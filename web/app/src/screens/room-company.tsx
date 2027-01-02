import { useState } from 'preact/hooks'

import type { ComesOnWith, LightSource, Room, RoomRowRead } from '../api/types'
import { RemoveRow } from '../components/remove-row'
import { Select } from '../components/select'
import { SwitchLine } from '../components/switch'
import { Badge } from '../components/ui'
import { LINE_WIDTH, MOST_OTHERS, WHEN, companyText, howItsRoomLeads, ledFrom, neverComesOn, sourceKey, sourceKind, sourceName, troubleOf, whatCanLead, withLink, withTime, withoutLink } from './company-view'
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
  const [picked, pick] = useState<LightSource | null>(null)
  const groups = whatCanLead(room, row, rooms, lights.forRooms)
  const source = groups.flatMap(({ options }) => options).find(({ value }) => picked !== null && sourceKey(value) === sourceKey(picked))?.value ?? null
  if (row.comes_on_with.others.length >= MOST_OTHERS) return <span class="rowhint">{MOST_OTHERS} others is all a light comes on with</span>
  return (
    <span class="addrow">
      <Select<LightSource | null> label="Another room, lamp, group or channel" value={source} choices={[[null, 'Choose a room or a light']]} groups={groups} pick={pick} />
      <button
        class="btn sm"
        disabled={source === null}
        onClick={() => {
          if (source === null) return
          add(withLink(row, source))
          pick(null)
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
          <span class="wide">
            <SwitchLine text={`${room.name || 'this room'}, its own room`} on={own} onToggle={() => change({ ...row.comes_on_with, own: !own })} />{' '}
            <span class="how">{howItsRoomLeads(row)}</span>
          </span>
          {others.map((link) => {
            const source = sourceName(link.source, lights.names)
            const trouble = troubleOf(link)
            return (
              <span class="addrow wide" key={sourceKey(link.source)}>
                <span class="sname">{source}</span>
                <Badge>{sourceKind(link.source)}</Badge>
                <Select label={`${source}: when`} value={link.when} choices={WHEN} pick={(when) => change(withTime(row, link.source, when))} />
                {trouble && <span class="lost">{trouble}</span>}
                <span class="spacer" />
                <RemoveRow label={`${name} no longer comes on with ${source}`} remove={() => change(withoutLink(row, link.source))} />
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
