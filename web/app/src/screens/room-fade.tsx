import { useState } from 'preact/hooks'

import { api, awaitOperation } from '../api/client'
import type { LampFade, Operation, Room } from '../api/types'
import { ADAPTER } from '../format'
import { RECONCILE_MS, useLive, usePoll } from '../hooks'
import { failureOf } from '../toast'
import { ExtendedFade } from './fade-fields'
import {
  FADE_RATES,
  FADE_TIMES,
  type FadeChoice,
  type FadeEnding,
  type FadeNote,
  channelsText,
  extendedHint,
  fadeEnding,
  fadeNotes,
  heldByAll,
  lampsKey,
  rateOfTheRoom,
  requestOf,
  roomOfLamp,
  slowestOf,
  wantedGroups,
  writtenNotes,
  writtenSoFar,
} from './fade-view'
import { Field } from './key-fields'
import { type Lights, shortOf } from './key-names'
import { targetName } from './key-view'
import { useLeaveGuard } from './leave-guard'
import { tooSlowText } from './sensors-view'

const LEAVE = 'leave as it is'
const UNTOLD = ''
const LOOK = { number: 'num', by: 'unit', unit: 'sel' }

const useFade = (id: number, revision: number) => useLive(() => api.roomFade(id), ['physical_devices', 'virtual_lamps', 'groups'], { deps: [id, revision] })

function Choice({ label, value, choices, pick }: { label: string; value: number | null; choices: readonly (readonly [number, string])[]; pick: (value: number | null) => void }) {
  return (
    <select class="sel" aria-label={label} value={value === null ? UNTOLD : String(value)} onChange={(e) => pick(e.currentTarget.value === UNTOLD ? null : Number(e.currentTarget.value))}>
      <option value={UNTOLD}>{LEAVE}</option>
      {choices.map(([choice, text]) => (
        <option key={choice} value={String(choice)}>
          {text}
        </option>
      ))}
    </select>
  )
}

function LampLink({ lamp, lights }: { lamp: LampFade; lights: Lights }) {
  const name = targetName({ scope: 'virtual_lamp', adapter_id: lamp.adapter_id, id: lamp.id }, lights.names)
  return lamp.short_address === null ? <span>{name}</span> : <a href={`#/devices/${lamp.short_address}/levels`}>{name}</a>
}

function Note({ note, lights }: { note: FadeNote; lights: Lights }) {
  return (
    <span class={note.warn && note.lamps.length === 0 ? 'lost' : undefined}>
      {note.warn && note.lamps.length > 0 ? <span class="lost">{note.lead}</span> : note.lead}{' '}
      {note.lamps.map(({ lamp, text }, index) => (
        <span key={`${lamp.adapter_id}/${lamp.id}`}>
          {index > 0 && ', '}
          <LampLink lamp={lamp} lights={lights} />
          {text}
        </span>
      ))}
      {note.more > 0 && ` and ${note.more} more`}
      {note.tail && ` ${note.tail}`}
      {note.lamps.length > 0 && !note.tail && '. '}
    </span>
  )
}

type Writing = { kind: 'busy'; text: string } | { kind: 'done'; op: Operation; lamps: string } | { kind: 'lost'; why: string }

const BUSY: Writing = { kind: 'busy', text: 'Writing…' }
const NOT_KNOWN = 'The controller took the write, but how it ended is not known. Above is what it knows of the lamps now.'
const NO_ANSWER = 'The controller did not answer, so it is not known whether the lamps are being written.'

function endingOf(ended: FadeEnding, lamps: string): Writing {
  if (ended.kind === 'done') return { ...ended, lamps }
  if (ended.kind === 'not_known') return { kind: 'lost', why: NOT_KNOWN }
  const { status, text } = failureOf(ended.why)
  return { kind: 'lost', why: status === undefined ? NO_ANSWER : `Not written: ${text}` }
}

function Fields({ chosen, pick }: { chosen: FadeChoice; pick: (part: Partial<FadeChoice>) => void }) {
  return (
    <>
      <Field k="Fade time" hint="On, off and every change of level.">
        <Choice label="Fade time" value={chosen.time} choices={[[0, '0, use the extended one'], ...FADE_TIMES]} pick={(time) => pick({ time })} />
      </Field>
      <Field k="Extended fade time" hint={extendedHint(chosen)}>
        <ExtendedFade ms={chosen.extended} untold={LEAVE} look={LOOK} change={(extended) => pick({ extended })} />
      </Field>
      <Field k="Fade rate" hint={`While a key is held.${chosen.rate === null ? '' : ` DALI value ${chosen.rate}.`}`}>
        <Choice label="Fade rate" value={chosen.rate} choices={FADE_RATES.map(([rate, text]) => [rate, `${text} from dim to full`] as const)} pick={(rate) => pick({ rate })} />
      </Field>
    </>
  )
}

export function FadeCard({ room, lights, locked, unsaved }: { room: Room; lights: Lights; locked: boolean; unsaved: boolean }) {
  const { data: fade, error, reload } = useFade(room.id, room.revision)
  const [picked, setPicked] = useState<Partial<FadeChoice>>({})
  const [writing, setWriting] = useState<Writing | null>(null)
  const isPicked = fade !== null && Object.keys(picked).length > 0 && requestOf(fade, { ...heldByAll(fade), ...picked }) !== null
  const [, leaveBar] = useLeaveGuard(isPicked ? 'The fade' : null, () => setPicked({}))
  if (room.rows.length === 0) return null
  if (!fade) return <div class="card empty">{error ? `The fade could not be read: ${error}` : 'Reading the fade…'}</div>
  const chosen = { ...heldByAll(fade), ...picked }
  const request = requestOf(fade, chosen)
  const isBusy = writing?.kind === 'busy'
  const slow = tooSlowText(room, slowestOf(fade, chosen))
  const channels = channelsText(fade.channels.map((id) => targetName({ scope: 'cluster_channel', id }, lights.names)))
  const pick = (part: Partial<FadeChoice>) => {
    setPicked((now) => ({ ...now, ...part }))
    setWriting(null)
  }
  const write = async () => {
    if (request === null) return
    setWriting(BUSY)
    const count = (op: Operation) => op.result && setWriting({ kind: 'busy', text: writtenSoFar(op, fade) })
    const ended = await fadeEnding(() => api.writeRoomFade(room.id, request), (accepted) => awaitOperation(accepted, count))
    await reload()
    setWriting(endingOf(ended, lampsKey(fade)))
    if (ended.kind === 'done' && ended.op.status === 'succeeded') setPicked({})
  }
  const done = writing?.kind === 'done' && writing.lamps === lampsKey(fade) ? writing.op : null
  const notes = done ? writtenNotes(done, fade) : fade.lamps.length > 0 ? fadeNotes(fade, chosen) : []
  return (
    <section class="card">
      <header>
        <h3>Fade</h3>
        <span class="spacer" />
        <span class="rowhint">kept in the lamps</span>
      </header>
      <fieldset disabled={locked || isBusy || fade.lamps.length === 0}>
        <Fields chosen={chosen} pick={pick} />
      </fieldset>
      <div class="foot">
        <span role="status">
          {writing?.kind === 'busy' && writing.text}
          {writing?.kind === 'lost' && <span class="lost">{writing.why} </span>}
          {!isBusy && notes.map((note, index) => <Note key={index} note={note} lights={lights} />)}
          {!isBusy && channels}
          {!isBusy && slow && <span class="lost"> {slow}</span>}
          {unsaved && request !== null && !isBusy && <span class="lost"> Save the room first: the fade goes to the lamps it is saved with.</span>}
        </span>
        <span class="spacer" />
        <button class="btn sm" disabled={locked || isBusy || unsaved || request === null} onClick={() => void write()}>
          {done && request !== null ? 'Write again' : 'Write to all lamps'}
        </button>
      </div>
      {leaveBar}
    </section>
  )
}

export function RoomOfTheLamp({ short }: { short: number }) {
  const rooms = usePoll(api.rooms, RECONCILE_MS).data?.rooms ?? []
  const lamps = usePoll(() => api.virtualLamps(ADAPTER), RECONCILE_MS).data?.virtual_lamps ?? []
  const matrix = usePoll(() => api.groupMatrix(ADAPTER), RECONCILE_MS).data?.rows ?? []
  const own = lamps.filter((lamp) => shortOf(lamp) === short).map((lamp) => lamp.virtual_lamp_id)
  const room = roomOfLamp(rooms, { adapter: ADAPTER, lamps: own, groups: wantedGroups(matrix, own) })
  if (room === null) return null
  return (
    <div class="attr">
      <span class="k">Room</span>
      <span class="v plain">
        <a class="roomlink" href={`#/rooms/${room.id}`}>
          {room.name}
        </a>
      </span>
      <span />
      <span class="note">the fade of all its lamps at once is written there</span>
    </div>
  )
}

export function HowFast({ roomId, name }: { roomId: number; name: string }) {
  const { data: fade } = useFade(roomId, 0)
  return (
    <Field k="How fast" hint="The fade rate its lamps hold.">
      {fade && <span>{rateOfTheRoom(fade)}</span>}
      <a href={`#/rooms/${roomId}`}>{name}</a>
    </Field>
  )
}
