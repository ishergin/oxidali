import { useEffect, useState } from 'preact/hooks'

import { ApiError, api } from '../api/client'
import type { MasterNight, MasterRow, MasterSwitch, MasterTarget } from '../api/types'
import { useConfirmTap } from '../components/ui'
import { LEVEL_MAX, lightShare } from '../format'
import { usePoll } from '../hooks'
import { nav, releaseRoute } from '../router'
import { errorMessage } from '../toast'
import { ButtonsToWrite, leaveInTheButtons } from './button-copies'
import { copiesOfMasters } from './button-copies-view'
import { Num, Select } from './key-fields'
import { type Lights, useLights } from './key-names'
import { masterText } from './key-view'
import { useLeaveGuard } from './leave-guard'
import { MasterRun } from './master-run'
import { StateNow, TurnNow } from './masters'
import {
  BLANK,
  MASTER_NAME_PROBLEMS,
  type MasterDraft,
  NIGHTS,
  NIGHT_LIGHT_MOST_S,
  draftOfMaster,
  isRoom,
  isSameMaster,
  masterBody,
  masterRefusal,
  movedPlace,
  offChoices,
  offOf,
  onChoices,
  onOf,
  placeBadge,
  placeHref,
  placeKey,
  placeName,
  placesToOffer,
  withPlace,
  withPlaceChange,
  withoutPlace,
} from './masters-view'
import { KeysCard, useRoomKeys } from './room-keys'
import { devicesInRoom, ledMaster, silentKeys } from './room-keys-view'
import { Pause, ShowHeld, Strip, TableNotes, useStandby } from './room-parts'
import { nameProblem, pauseText, refusedBy, sentence } from './rooms-view'

const DELETE_CONFIRM_MS = 10_000

const WIDTHS = ['92px', 'auto', '27%', '25%', '128px', '54px']

interface Editing {
  draft: MasterDraft
  id: number | null
  masters: readonly MasterSwitch[]
  lights: Lights
  isNightUnchosen: boolean
  change: (draft: MasterDraft) => void
}

function PlaceName({ row, lights }: { row: MasterRow; lights: Lights }) {
  const { target } = row
  const [name, href] = [placeName(target, lights.names), placeHref(target)]
  return (
    <>
      {href ? <a href={href}>{name}</a> : name} <span class="badge">{placeBadge(target)}</span>
      {row.missing && <span class="rowhint warn">not there any more</span>}
    </>
  )
}

function OffCell({ row, name, lights, change }: { row: MasterRow; name: string; lights: Lights; change: (change: Partial<MasterRow>) => void }) {
  const { target, off } = row
  return (
    <span class="how2">
      <Select label={`${name}, switching off`} value={off.kind} choices={offChoices(target, lights.names)} pick={(kind) => change({ off: offOf(kind, off) })} />
      {off.kind === 'night_light_first' && (
        <span class="pz">
          <Num label={`${name}, night light, seconds`} value={off.seconds} min={1} max={NIGHT_LIGHT_MOST_S} change={(seconds) => change({ off: { ...off, seconds } })} />
          <span class="unit">s</span>
        </span>
      )}
    </span>
  )
}

function OnCell({ row, name, lights, change }: { row: MasterRow; name: string; lights: Lights; change: (change: Partial<MasterRow>) => void }) {
  const { target, on } = row
  const isInARoom = target.scope !== 'master_switch' && !isRoom(target) && lights.isInARoom(target)
  return (
    <span class="how2">
      <Select label={`${name}, switching on`} value={on.kind} choices={onChoices(target, lights.names, isInARoom)} pick={(kind) => change({ on: onOf(kind, on) })} />
      {on.kind === 'at_level' && (
        <span class="pz">
          <Num label={`${name}, level, 1 to ${LEVEL_MAX}`} value={on.level} min={1} max={LEVEL_MAX} change={(level) => change({ on: { ...on, level } })} />
          <span class="unit">{lightShare(on.level)}</span>
        </span>
      )}
    </span>
  )
}

function PlaceRow({ draft, index, lights, change }: Omit<Editing, 'id' | 'masters' | 'isNightUnchosen'> & { index: number }) {
  const row = draft.rows[index]
  const last = index === draft.rows.length - 1
  const name = placeName(row.target, lights.names)
  const put = (part: Partial<MasterRow>) => change(withPlaceChange(draft, index, part))
  return (
    <tr>
      <td class="o">
        <span class="ord">
          <button class="btn sm ghost" disabled={index === 0} aria-label={`Move ${name} up`} onClick={() => change(movedPlace(draft, index, -1))}>
            ↑
          </button>
          <button class="btn sm ghost" disabled={last} aria-label={`Move ${name} down`} onClick={() => change(movedPlace(draft, index, 1))}>
            ↓
          </button>
        </span>
      </td>
      <th scope="row">
        <PlaceName row={row} lights={lights} />
      </th>
      <td data-c="Switching off">
        <OffCell row={row} name={name} lights={lights} change={put} />
      </td>
      <td data-c="Switching on">
        <OnCell row={row} name={name} lights={lights} change={put} />
      </td>
      <td data-c="Pause to the next">
        {!last && (
          <span class={`pz${row.pause_ms === null ? '' : ' own'}`}>
            <Pause
              label={`Pause between ${name} and the next row, seconds; empty is the common one`}
              value={row.pause_ms}
              placeholder={pauseText(draft.pause_ms)}
              change={(pause_ms) => put({ pause_ms })}
            />
            <span class="unit">s</span>
          </span>
        )}
      </td>
      <td class="last">
        <button class="x" aria-label={`Take ${name} out of the list`} onClick={() => change(withoutPlace(draft, index))}>
          ×
        </button>
      </td>
    </tr>
  )
}

function AddPlace({ draft, id, masters, lights, isNightUnchosen, change }: Editing) {
  const groups = placesToOffer(draft, id, { masters, rooms: lights.rooms, names: lights.names, members: lights.members }, lights.forRooms)
  const offered = groups.flatMap(({ options }) => options)
  const add = (key: string) => {
    const target: MasterTarget | undefined = offered.find((one) => placeKey(one.target) === key)?.target
    if (target) change(withPlace(draft, target, isNightUnchosen))
  }
  return (
    <select class="sel" aria-label="Add a room, a light or a master switch" value="" onChange={(e) => add(e.currentTarget.value)}>
      <option value="">{offered.some(({ why }) => why === null) ? 'Add a room, a light or a master switch…' : 'Nothing is left to add'}</option>
      {groups.map(({ label, options }) => (
        <optgroup key={label} label={label}>
          {options.map(({ target, label: name, why }) => (
            <option key={placeKey(target)} value={placeKey(target)} disabled={why !== null}>
              {why === null ? name : `${name}: ${why}`}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  )
}

function OrderCard({ most, locked, chooseNight, ...editing }: Editing & { most: number; locked: boolean; chooseNight: (night: MasterNight) => void }) {
  const { draft, lights, change } = editing
  const isFull = draft.rows.length >= most
  return (
    <section class="card">
      <header>
        <h3>Order</h3>
        <span class="spacer" />
        <label class="lab">
          Pause between steps
          <Pause label="Pause between steps, seconds" value={draft.pause_ms} disabled={locked} change={(pause_ms) => change({ ...draft, pause_ms: pause_ms ?? 0 })} />s
        </label>
      </header>
      {draft.rows.length === 0 && (
        <div class="empty">
          <b>The list is empty</b>
          Add what goes out first, then the next one. Switching on comes back from the last row to the first.
        </div>
      )}
      {draft.rows.length > 0 && (
        <fieldset class="rtw" disabled={locked}>
          <table class="rt">
            <colgroup>
              {WIDTHS.map((width, index) => (
                <col key={index} style={{ width }} />
              ))}
            </colgroup>
            <thead>
              <tr>
                <th scope="col">Order</th>
                <th scope="col">Room, light or master switch</th>
                <th scope="col">Switching off ↓</th>
                <th scope="col">Switching on ↑</th>
                <th scope="col">Pause to next</th>
                <th scope="col">
                  <span class="vh">Take out</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {draft.rows.map((row, index) => (
                <PlaceRow key={placeKey(row.target)} draft={draft} index={index} lights={lights} change={change} />
              ))}
            </tbody>
          </table>
        </fieldset>
      )}
      <fieldset class="panel" disabled={locked}>
        {isFull ? <span>{most} rows is all a master switch holds.</span> : <AddPlace {...editing} />}
        <span class="spacer" />
        <label class="lab">
          Switching off begins the night
          <Select label="Switching off begins the night" value={draft.night} choices={NIGHTS} pick={chooseNight} />
        </label>
        {draft.night !== 'nowhere' && (
          <span class="wide">
            Not earlier than the hour “not before”, which is set in <a href="#/rooms">Rooms</a>.
          </span>
        )}
      </fieldset>
    </section>
  )
}

function whyNot(e: unknown, draft: MasterDraft, lights: Lights): string {
  if (!(e instanceof ApiError)) return errorMessage(e)
  return masterRefusal(e.body, draft, lights.names) ?? refusedBy(e.code) ?? errorMessage(e)
}

function PartOf({ master, masters }: { master: MasterSwitch; masters: readonly MasterSwitch[] }) {
  const holders = masters.filter(({ id }) => master.part_of.includes(id))
  if (holders.length === 0) return null
  return (
    <p class="hint">
      Also part of{' '}
      {holders.map(({ id, name }, index) => (
        <span key={id}>
          {index > 0 && ', '}
          <a href={`#/master-switches/${id}`}>{name}</a>
        </span>
      ))}
      : what is changed here changes there too.
    </p>
  )
}

interface Edit {
  base: MasterSwitch | null
  draft: MasterDraft
}

export function MasterSwitchScreen({ id }: { id: number | null }) {
  const { data, error, publish, reload } = usePoll(api.masterSwitches)
  const lights = useLights()
  const wall = useRoomKeys()
  const standby = useStandby()
  const [edit, setEdit] = useState<Edit | null>(null)
  const [why, setWhy] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [isNightChosen, setNightChosen] = useState(false)
  const [confirming, tap] = useConfirmTap<'delete'>(DELETE_CONFIRM_MS)
  const drop = () => {
    setEdit(null)
    setNightChosen(false)
    setWhy(null)
    void reload()
  }
  const polled = data?.master_switches.find((master) => master.id === id)
  useEffect(() => {
    const isSaved = edit?.base && polled && polled.revision !== edit.base.revision && isSameMaster(polled, edit.draft)
    if (!isSaved) return
    setEdit(null)
    setWhy(null)
  }, [data])
  const [, leaveBar] = useLeaveGuard(edit ? 'The master switch' : null, drop)
  const held = edit?.base ?? polled ?? null
  if (!data || (id !== null && !held)) {
    return (
      <div class="rooms">
        <div class="crumbs">
          <a href="#/master-switches">Master switches</a>
        </div>
        <TableNotes list={data} standby={standby} />
        {data?.diagnostic !== 'unreadable' && (
          <div class="card empty">{data ? 'There is no such master switch.' : error ? `The master switches could not be read: ${error}` : 'Reading the master switch…'}</div>
        )}
      </div>
    )
  }
  const masters = data.master_switches
  const start = held ? draftOfMaster(held) : BLANK
  const draft = edit?.draft ?? start
  const locked = standby || busy || data.diagnostic === 'unreadable'
  const problem = nameProblem(draft.name, masters, id)
  const isUntouched = id === null && draft.name === '' && draft.rows.length === 0
  const change = (next: MasterDraft) => setEdit(next.name === start.name && isSameMaster(next, start) ? null : { base: held, draft: next })
  const chooseNight = (night: MasterNight) => {
    setNightChosen(true)
    change({ ...draft, night })
  }
  const attempt = async (act: () => Promise<void>) => {
    setBusy(true)
    setWhy(null)
    try {
      await act()
    } catch (e) {
      setWhy(whyNot(e, draft, lights))
      void reload()
    }
    setBusy(false)
  }
  const save = () =>
    attempt(async () => {
      if (held === null) {
        const added = await api.addMasterSwitch(masterBody(draft))
        releaseRoute()
        return nav(`/master-switches/${added.id}`)
      }
      const saved = await api.saveMasterSwitch(held.id, masterBody(draft, held.revision))
      publish({ ...data, master_switches: masters.map((one) => (one.id === saved.id ? saved : one)) })
      setEdit(null)
    })
  const remove = (master: MasterSwitch) =>
    attempt(async () => {
      const { keys } = await api.deleteMasterSwitch(master.id, master.revision)
      leaveInTheButtons(keys)
      releaseRoute()
      nav('/master-switches')
    })
  const reread = () => Promise.all([reload(), wall.reload()])
  const now = polled ?? held
  const silent = held && confirming === 'delete' ? silentKeys(devicesInRoom(held.keys, wall.devices, wall.nameOf, masterText), 'master switch') : null
  return (
    <div class="rooms">
      <div class="crumbs">
        <a href="#/master-switches">Master switches</a> / {held?.name ?? 'New'}
      </div>
      <div class="head">
        <input
          class={`h1-edit${held && draft.name !== held.name ? ' dirty' : ''}`}
          value={draft.name}
          placeholder="Name"
          disabled={locked}
          aria-label="Name of the master switch"
          aria-invalid={problem !== null && !isUntouched}
          onInput={(e) => change({ ...draft, name: e.currentTarget.value })}
        />
        {problem && !isUntouched && <span class="lost">{MASTER_NAME_PROBLEMS[problem]}</span>}
        {now && !edit && <StateNow master={now} masters={masters} lights={lights} />}
        <span class="spacer" />
        {why && <span class="lost">Not saved</span>}
        {now && !edit && <TurnNow master={now} masters={masters} lights={lights} locked={locked} />}
        {held && (
          <button class={`btn ${confirming === 'delete' ? 'sure' : 'ghost'}`} disabled={locked} onClick={() => tap('delete', () => void remove(held))}>
            {confirming === 'delete' ? 'Sure?' : 'Delete'}
          </button>
        )}
        <button class="btn ghost" disabled={busy || (held !== null && !edit)} onClick={held === null && !edit ? () => nav('/master-switches') : drop}>
          Cancel
        </button>
        <button class="btn primary" disabled={!edit || locked || problem !== null || (draft.rows.length === 0 && start.rows.length > 0) || (id === null && draft.rows.length === 0)} onClick={() => void save()}>
          {held === null ? 'Add' : 'Save'}
        </button>
      </div>
      <TableNotes list={data} standby={standby} />
      {now && <ButtonsToWrite place={`master switch ${now.id}`} copies={copiesOfMasters([now])} wall={wall} locked={locked} changed={reread} />}
      {silent && (
        <Strip title={silent.title}>
          <span>{silent.text}. The buttons on the wall forget the master switch when they are written. The lamps stay as they are now.</span>
        </Strip>
      )}
      {why && (
        <Strip title={edit ? 'Not saved' : 'Not done'} error>
          <span>{sentence(why)}</span>
          <span class="spacer" />
          {edit && held && <ShowHeld show={drop} />}
        </Strip>
      )}
      <OrderCard
        draft={draft}
        id={id}
        masters={masters}
        lights={lights}
        isNightUnchosen={id === null && !isNightChosen}
        change={change}
        chooseNight={chooseNight}
        most={data.limits.rows}
        locked={locked}
      />
      {draft.rows.length > 0 && <MasterRun draft={draft} masters={masters} rooms={lights.rooms} lights={lights} />}
      {now && <PartOf master={now} masters={masters} />}
      {now && (
        <div class="cols even">
          <KeysCard leads={ledMaster(now, masters)} wall={wall} lights={lights} locked={locked} changed={() => void reread()} />
        </div>
      )}
      {!now && <p class="hint">Keys are chosen here once the master switch is added.</p>}
      {leaveBar}
    </div>
  )
}
