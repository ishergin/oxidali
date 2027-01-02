import type { ComponentChildren } from 'preact'

import { Pause } from './room-parts'
import { pauseText } from './rooms-view'

interface OrderCellProps {
  name: string
  index: number
  isLast: boolean
  move: (by: -1 | 1) => void
}

export function OrderCell({ name, index, isLast, move }: OrderCellProps) {
  return (
    <td class="o">
      <span class="ord">
        <button class="btn sm ghost" aria-label={`Move ${name} up`} disabled={index === 0} onClick={() => move(-1)}>
          ↑
        </button>
        <button class="btn sm ghost" aria-label={`Move ${name} down`} disabled={isLast} onClick={() => move(1)}>
          ↓
        </button>
      </span>
    </td>
  )
}

interface PauseCellProps {
  label: string
  isLast: boolean
  value: number | null
  common: number
  change: (pause_ms: number | null) => void
}

export function PauseCell({ label, isLast, value, common, change }: PauseCellProps) {
  return (
    <td data-c="Pause to the next">
      {!isLast && (
        <span class="pz">
          <Pause label={`${label}, seconds; empty is the common one`} value={value} placeholder={pauseText(common)} change={change} />
          <span class="unit">s</span>
        </span>
      )}
    </td>
  )
}

interface OrderedTableProps {
  widths: readonly string[]
  heads: readonly ComponentChildren[]
  locked: boolean
  children: ComponentChildren
}

export function OrderedTable({ widths, heads, locked, children }: OrderedTableProps) {
  return (
    <fieldset class="table-wrap" disabled={locked}>
      <table class="rt">
        <colgroup>
          {widths.map((width, index) => (
            <col key={index} style={{ width }} />
          ))}
        </colgroup>
        <thead>
          <tr>
            {['Order', ...heads, 'Pause to next'].map((head, index) => (
              <th scope="col" key={index}>
                {head}
              </th>
            ))}
            <th scope="col">
              <span class="vh">Take out</span>
            </th>
          </tr>
        </thead>
        <tbody>{children}</tbody>
      </table>
    </fieldset>
  )
}
