import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputDeviceSummary } from '../api/types'
import { ADAPTER, pad2 } from '../format'
import { useLive } from '../hooks'
import { nav } from '../router'
import { errorMessage, notify } from '../toast'
import { Field, OnePlace } from './key-fields'
import { EVERYTHING } from './key-form'
import { LAYOUTS, type Layout, type Planned, type Spot, otherButtons, planOf, roomSpots, sameKeys, twoScenes } from './key-layouts'
import type { Lights } from './key-names'
import { useButtons } from './use-buttons'

const NO_ROWS: InputDeviceSummary[] = []

const codeOf = (spot: Spot) => `${spot.scope}/${'id' in spot ? spot.id : ''}`

const calledBy = (row: InputDeviceSummary) => row.name || `SA ${pad2(row.short_address)}`

function LayoutRow({ on, title, text, pick }: { on: boolean; title: string; text: string; pick: () => void }) {
  return (
    <button class={`layout${on ? ' on' : ''}`} aria-pressed={on} onClick={pick}>
      <span class="n">{title}</span>
      <span class="t">{text}</span>
    </button>
  )
}

export function NewButton({
  short,
  lights,
  plan,
  busy,
  propose,
  save,
}: {
  short: number
  lights: Lights
  plan: readonly Planned[]
  busy: boolean
  propose: (plan: readonly Planned[]) => void
  save: () => void
}) {
  const rows = useLive(() => api.inputDevices(ADAPTER), ['input']).data?.input_devices ?? NO_ROWS
  const { buttons } = useButtons(rows)
  const burnt = otherButtons(rows, short).filter((row) => buttons.get(row.short_address)?.presence.link === 'not_answering')
  const alike = otherButtons(rows, short).filter((row) => !burnt.includes(row) && buttons.get(row.short_address)?.port_mode === 'four_keys')
  const [chosen, choose] = useState<Layout | number | null>(null)
  const [unread, setUnread] = useState(false)
  const inRooms = roomSpots(lights.rooms).map(({ spot, name }) => ({ value: spot as Spot, label: name }))
  const inGroups = lights.forActions[0].options.map(({ value, label }) => ({ value: value as Spot, label }))
  const all = { value: EVERYTHING as Spot, label: 'all lamps' }
  const offered = [
    { label: 'Rooms', options: inRooms },
    { label: 'Groups', options: inGroups },
    { label: 'Everything', options: inRooms.length + inGroups.length === 0 ? [all] : [] },
  ]
  const spots = offered.flatMap(({ options }) => options)
  const [roomCode, setRoomCode] = useState<string | null>(null)
  const room = spots.find(({ value }) => codeOf(value) === roomCode) ?? spots[0]
  const lay = (layout: Layout, spot: Spot) => {
    choose(layout)
    setRoomCode(codeOf(spot))
    const peers = spot.scope === 'room' ? inRooms : inGroups.length > 0 ? inGroups : [all]
    propose(planOf(layout, peers.map(({ value }) => value), spot, EVERYTHING, twoScenes(lights.names.scenes)))
  }
  const copy = async (from: number) => {
    try {
      const [{ keys }, { settings }] = await Promise.all([api.keys(ADAPTER, from), api.buttonSettings(ADAPTER, from)])
      setUnread(settings === null)
      choose(from)
      propose(sameKeys(keys))
    } catch (error) {
      notify('Same keys', 'failed', errorMessage(error))
    }
  }
  const moveTo = (code: string | null) => {
    setRoomCode(code)
    const spot = spots.find(({ value }) => codeOf(value) === code)
    if (spot && typeof chosen === 'string') lay(chosen, spot.value)
  }
  return (
    <aside class="card">
      <header>
        <h3>What is this button for</h3>
      </header>
      <fieldset disabled={busy}>
        <Field k="Room">
          <OnePlace
            label="Room"
            value={codeOf(room.value)}
            text={String}
            groups={offered.map(({ label, options }) => ({ label, options: options.map((one) => ({ value: codeOf(one.value), label: one.label })) }))}
            pick={moveTo}
          />
        </Field>
        {LAYOUTS.map(([layout, title, text]) => (
          <LayoutRow key={layout} on={chosen === layout} title={title} text={text} pick={() => lay(layout, room.value)} />
        ))}
        {alike.map((row) => (
          <LayoutRow
            key={row.short_address}
            on={chosen === row.short_address}
            title={`Same keys as «${calledBy(row)}»`}
            text="its actions, without its rules"
            pick={() => void copy(row.short_address)}
          />
        ))}
        {burnt.map((row) => (
          <LayoutRow
            key={row.short_address}
            on={false}
            title={`Instead of «${calledBy(row)}»`}
            text="it does not answer; this one takes its address, name, keys and rules"
            pick={() => nav(`/input-devices/${row.short_address}/settings`)}
          />
        ))}
      </fieldset>
      <div class="foot">
        {plan.length > 0 && <span class="lost">{busy ? `Writing to the button, ${plan.length} left…` : 'Not saved'}</span>}
        {typeof chosen === 'number' && plan.length === 0 && (
          <span class={unread ? 'lost' : undefined}>
            {unread ? 'The settings of that button have not been read yet: open its page, then try again.' : 'Nothing to copy: that button has no actions.'}
          </span>
        )}
        <span class="footacts">
          <button
            class="btn ghost"
            disabled={busy || plan.length === 0}
            onClick={() => {
              choose(null)
              propose([])
            }}
          >
            Undo
          </button>
          <button class="btn primary" disabled={busy || plan.length === 0} onClick={save}>
            Save
          </button>
        </span>
      </div>
    </aside>
  )
}
