import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { InputDeviceSummary, KeyTarget } from '../api/types'
import { ADAPTER, pad2 } from '../format'
import { useLive } from '../hooks'
import { nav } from '../router'
import { errorMessage, notify } from '../toast'
import { Field, Select } from './key-fields'
import { LAYOUTS, type Layout, type Planned, otherButtons, planOf, sameKeys, twoScenes } from './key-layouts'
import type { Lights } from './key-names'
import { useButtons } from './use-buttons'

const EVERYTHING: KeyTarget = { scope: 'broadcast', adapter_id: ADAPTER }
const NO_ROWS: InputDeviceSummary[] = []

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
  const groups = lights.forActions[0].options
  const rooms = groups.length > 0 ? groups : [{ value: EVERYTHING, label: 'all lamps' }]
  const [roomCode, setRoomCode] = useState<string | null>(null)
  const room = rooms.find(({ value }) => JSON.stringify(value) === roomCode) ?? rooms[0]
  const lay = (layout: Layout, target: KeyTarget) => {
    choose(layout)
    propose(planOf(layout, rooms.map(({ value }) => value), target, EVERYTHING, twoScenes(lights.names.scenes)))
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
  const moveTo = (code: string) => {
    setRoomCode(code)
    const target = rooms.find(({ value }) => JSON.stringify(value) === code)
    if (target && typeof chosen === 'string') lay(chosen, target.value)
  }
  return (
    <aside class="card">
      <header>
        <h3>What is this button for</h3>
      </header>
      <fieldset disabled={busy}>
        <Field k="Room">
          <Select
            label="Room"
            value={JSON.stringify(room.value)}
            choices={rooms.map(({ value, label }) => [JSON.stringify(value), label] as const)}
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
