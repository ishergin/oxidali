import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { MasterRow, MasterSwitch } from '../api/types'
import { Loaded } from '../components/loaded'
import { Badge } from '../components/ui'
import { usePoll } from '../hooks'
import { nav } from '../router'
import { mutateBusy } from '../toast'
import { ButtonsToClear, ButtonsToWrite } from './button-copies'
import { copiesOfMasters } from './button-copies-view'
import { type Lights, useLights } from './key-names'
import { isMasterLit, nightSays, pauseSays, placeBadge, placeHref, placeKey, placeName, rowSays, stateSays, stepsOf, turnsNow } from './masters-view'
import { DeviceLinks, type WallKeys, useRoomKeys } from './room-keys'
import { devicesInRoom, linksInRoom } from './room-keys-view'
import { RoomTabs, TableNotes, useStandby } from './room-parts'

function StepChip({ row, pause, last, lights }: { row: MasterRow; pause: number; last: boolean; lights: Lights }) {
  const name = placeName(row.target, lights.names)
  const href = placeHref(row.target)
  const says = rowSays(row, row.target.scope !== 'master_switch' && row.target.scope !== 'room' && lights.isInARoom(row.target))
  return (
    <li>
      <span class="step">
        <span>
          {href ? <a href={href}>{name}</a> : <b>{name}</b>} {row.target.scope !== 'room' && <Badge>{placeBadge(row.target)}</Badge>}
        </span>
        <span class={`rowhint${row.missing ? ' lost' : ''}`}>{row.missing ? 'not there any more' : says}</span>
      </span>
      {!last && (
        <span class={`arrow${row.pause_ms === null ? '' : ' own'}`}>
          <span class="vh">{row.pause_ms === null ? 'pause ' : 'own pause '}</span>
          {pauseSays(pause)} <span aria-hidden="true">→</span>
        </span>
      )}
    </li>
  )
}

interface Shown {
  master: MasterSwitch
  masters: readonly MasterSwitch[]
  lights: Lights
  locked: boolean
}

export function TurnNow({ master, masters, lights, locked }: Shown) {
  const [busy, setBusy] = useState(false)
  const turn = (verb: 'on' | 'off') => void mutateBusy(`${master.name}, switch ${verb}`, setBusy, () => api.turnMasterSwitch(master.id, verb))
  const verb = turnsNow(stepsOf(master, masters), lights.forMasters)
  return (
    <button class="btn sm" disabled={locked || busy || !lights.forMasters.isRead || master.rows.length === 0} onClick={() => turn(verb)}>
      Switch {verb} now<span class="vh">, {master.name}</span>
    </button>
  )
}

export function StateNow({ master, masters, lights }: Pick<Shown, 'master' | 'masters' | 'lights'>) {
  const steps = stepsOf(master, masters)
  const lit = isMasterLit(steps, lights.forMasters)
  return <span class={`sub lamp${lit === null ? '' : lit ? ' on' : ' off'}`}>{stateSays(steps, lights.forMasters)}</span>
}

function MasterItem({ wall, ...shown }: Shown & { wall: WallKeys }) {
  const { master, masters, lights } = shown
  const { id, name, rows, keys, night, part_of } = master
  const links = linksInRoom(devicesInRoom(keys, wall.devices, wall.nameOf))
  const holders = masters.filter((one) => part_of.includes(one.id))
  return (
    <li class="mitem">
      <div class="mhead">
        <a class="mname" href={`#/master-switches/${id}`}>
          {name}
        </a>
        <StateNow master={master} masters={masters} lights={lights} />
        <span class="spacer" />
        <span class="acts">
          <TurnNow {...shown} />
          <a class="btn sm" href={`#/master-switches/${id}`} aria-label={`Edit ${name}`}>
            Edit
          </a>
        </span>
      </div>
      {rows.length === 0 ? (
        <span class="away lost">the list is empty, its rooms were deleted</span>
      ) : (
        <ol class="steps">
          {rows.map((row, index) => (
            <StepChip key={placeKey(row.target)} row={row} pause={row.pause_ms ?? master.pause_ms} last={index === rows.length - 1} lights={lights} />
          ))}
        </ol>
      )}
      <div class="mfoot">
        {links.length > 0 ? <DeviceLinks links={links} /> : <span class="away">no key yet</span>}
        {nightSays[night] && <span>{nightSays[night]}</span>}
        {holders.length > 0 && <span>Also part of {holders.map((one) => one.name).join(', ')}</span>}
      </div>
    </li>
  )
}

function NoMasters({ disabled }: { disabled: boolean }) {
  return (
    <div class="empty">
      <strong>No master switches yet</strong>
      One key for a floor or for the whole house: a list of rooms and lights that go out one after another and come on in the reverse order.
      <br />
      <button class="btn primary" disabled={disabled} onClick={() => nav('/master-switches/new')}>
        Add master switch
      </button>
    </div>
  )
}

export function MasterSwitchesScreen() {
  const { data, error, reload } = usePoll(api.masterSwitches)
  const lights = useLights()
  const wall = useRoomKeys()
  const standby = useStandby()
  const masters = data?.master_switches ?? []
  const locked = standby || data?.diagnostic === 'unreadable'
  const isFull = data !== null && masters.length >= data.limits.master_switches
  const reread = () => Promise.all([reload(), wall.reload()])
  return (
    <div class="rooms">
      <div class="head">
        <h1>Master switches</h1>
        <span class="spacer" />
        {isFull && <span class="sub">{data.limits.master_switches} master switches is all the controller keeps</span>}
        <button class="btn primary" disabled={locked || !data || isFull} onClick={() => nav('/master-switches/new')}>
          Add master switch
        </button>
      </div>
      <RoomTabs active="master-switches" />
      <TableNotes list={data} standby={standby} />
      <ButtonsToWrite place="every master switch" copies={copiesOfMasters(masters)} wall={wall} locked={locked} changed={reread} />
      <ButtonsToClear wall={wall} locked={locked} changed={reread} />
      {!data && <Loaded what="the master switches" data={data} error={error} />}
      {data && masters.length === 0 && data.diagnostic !== 'unreadable' && <NoMasters disabled={locked} />}
      {masters.length > 0 && (
        <>
          <section class="card">
            <ul class="mlist">
              {masters.map((master) => (
                <MasterItem key={master.id} master={master} masters={masters} lights={lights} wall={wall} locked={locked} />
              ))}
            </ul>
          </section>
          <p class="hint">
            Switching off goes from left to right, switching on comes back. A pause in bold is set in that step, the others are the common one. A key that switches both ways turns the master switch back when it is
            pressed again on the way. A light somebody touches with its own key meanwhile is left alone.
          </p>
        </>
      )}
    </div>
  )
}
