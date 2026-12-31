import { signal } from '@preact/signals'

import { api } from '../api/client'
import type { Room, RoomKey } from '../api/types'
import { errorMessage } from '../toast'
import { type ButtonCopy, type NotWritten, buttonNames, copiesToClear, copiesToWrite, leftTitle, stillRefused, waitingTitle, writeEach, writeText } from './button-copies-view'
import { stored } from './key-editor'
import type { WallKeys } from './room-keys'
import { Strip } from './room-parts'

const DELETED = 'deleted rooms'
const OLDER_MATTERS = 'This matters only while no controller answers.'
const DELETED_MATTERS = 'Only while no controller answers, or always if the button works by itself.'

const keysOfDeletedRooms = signal<readonly RoomKey[]>([])
const atWork = signal<{ place: string; copies: readonly ButtonCopy[]; at: number } | null>(null)
const lastRefused = signal<{ place: string; keys: readonly NotWritten[] } | null>(null)

export function leaveInTheButtons(keys: readonly RoomKey[]) {
  keysOfDeletedRooms.value = [...keysOfDeletedRooms.value, ...keys]
}

async function write({ key: { adapter_id, short_address, instance, gesture }, body, isDue }: ButtonCopy): Promise<string | null> {
  try {
    if (!isDue(await api.key(adapter_id, short_address, instance, gesture))) return null
    return (await stored(api.saveKey(adapter_id, short_address, instance, gesture, body))) ? null : 'the button did not confirm it'
  } catch (e) {
    return errorMessage(e)
  }
}

interface Shown {
  wall: WallKeys
  locked: boolean
  changed: () => Promise<unknown>
}

interface Work {
  place: string
  copies: readonly ButtonCopy[]
  title: (copies: readonly ButtonCopy[]) => string
  tail: string
  word: 'Write to' | 'Clear'
  done?: (written: readonly RoomKey[]) => void
}

async function writeAll({ place, copies, wall, changed, done }: Shown & Work) {
  lastRefused.value = null
  try {
    const { written, refused } = await writeEach(copies, wall, write, (at) => void (atWork.value = { place, copies, at }))
    lastRefused.value = { place, keys: refused }
    done?.(written)
    await changed()
  } finally {
    atWork.value = null
  }
}

function CopiesStrip(work: Shown & Work) {
  const { place, copies, title, tail, word, wall, locked } = work
  const running = atWork.value
  const mine = running?.place === place ? running : null
  const shown = mine?.copies ?? copies
  if (shown.length === 0) return null
  const refused = lastRefused.value?.place === place ? stillRefused(lastRefused.value.keys, copies) : []
  return (
    <Strip title={title(shown)}>
      <span role="status">
        {buttonNames(shown, wall)}. {tail}
        {refused.map(({ name, why }) => (
          <span class="rowhint warn" key={name}>
            {name}: {why}
          </span>
        ))}
      </span>
      <span class="spacer" />
      <button class="btn sm" disabled={locked || running !== null} onClick={() => void writeAll(work)}>
        {mine ? `Key ${mine.at + 1} of ${shown.length}…` : writeText(shown, word)}
      </button>
    </Strip>
  )
}

export function ButtonsToWrite({ place, rooms, ...shown }: Shown & { place: string; rooms: readonly Room[] }) {
  return <CopiesStrip place={place} copies={copiesToWrite(rooms)} title={waitingTitle} tail={OLDER_MATTERS} word="Write to" {...shown} />
}

export function ButtonsToClear(shown: Shown) {
  const { all, devices, read } = shown.wall
  const present = read ? all.map(({ short_address }) => short_address) : null
  const done = (written: readonly RoomKey[]) => void (keysOfDeletedRooms.value = keysOfDeletedRooms.value.filter((key) => !written.includes(key)))
  return (
    <CopiesStrip
      place={DELETED}
      copies={copiesToClear(keysOfDeletedRooms.value, devices, present)}
      title={leftTitle}
      tail={DELETED_MATTERS}
      word="Clear"
      done={done}
      {...shown}
    />
  )
}
