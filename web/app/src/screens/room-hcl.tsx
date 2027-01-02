import type { RoomRow, RoomRowRead } from '../api/types'
import { Chips } from '../components/chips'
import { LevelField } from '../components/level-field'
import type { Choice } from '../components/options'
import { LINE_WIDTH } from './company-view'
import { LEAST_LEVEL, byHclNow, whatTheySay } from './hcl-row-view'
import type { Lights } from './key-names'

export function ByHclText({ row, lights, isAtNight, isDraft }: { row: RoomRowRead; lights: Lights; isAtNight: boolean; isDraft: boolean }) {
  const { number, note, trouble } = byHclNow(row, isAtNight ? null : lights.burnsAt(row.target))
  return (
    <>
      <b class={isDraft ? 'dirty' : undefined}>by HCL</b> <span>{number}</span>
      {note && <span class="how">{note}</span>}
      {trouble && <span class="lost">{trouble}</span>}
    </>
  )
}

const USUAL_BY: readonly Choice<boolean>[] = [
  [false, 'a number'],
  [true, 'by HCL'],
]

export function HowItIsUsual({ name, row, change }: { name: string; row: RoomRowRead; change: (row: Partial<RoomRow>) => void }) {
  return (
    <tr class="corow">
      <td colSpan={LINE_WIDTH}>
        <fieldset class="panel" aria-label={`Usual brightness of ${name}`}>
          <b class="wide">Usual brightness of {name}</b>
          <span class="wide">
            <Chips label={`Usual brightness of ${name}`} choices={USUAL_BY} on={row.usual_by_hcl} pick={(usual_by_hcl) => change({ usual_by_hcl })} />
          </span>
          {row.usual_by_hcl && <span class="wide how">Comes on at what the schedule says at that minute, then follows it until somebody sets it by hand.</span>}
          {row.usual_by_hcl && (
            <span class="addrow wide">
              <span>When the schedule says nothing</span>
              <span class="roomlvl">
                <LevelField label={`${name}, usual without the schedule`} level={row.usual ?? LEAST_LEVEL} least={LEAST_LEVEL} set={(usual) => change({ usual })} />
              </span>
            </span>
          )}
          <span class="wide how">{whatTheySay(row)}</span>
        </fieldset>
      </td>
    </tr>
  )
}
