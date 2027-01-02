import type { RoomRow, RoomRowRead } from '../api/types'
import { LevelField } from '../components/level-field'
import { LINE_WIDTH } from './company-view'
import { LEAST_LEVEL, byHclNow, whatTheySay } from './hcl-row-view'
import type { Lights } from './key-names'
import { rowKey } from './rooms-view'

export function ByHclText({ row, lights, isAtNight, isDraft }: { row: RoomRowRead; lights: Lights; isAtNight: boolean; isDraft: boolean }) {
  const { number, note, trouble } = byHclNow(row, isAtNight ? null : lights.burnsAt(row.target))
  return (
    <>
      <b class={isDraft ? 'draft' : undefined}>by HCL</b> <span>{number}</span>
      {note && <span class="how">{note}</span>}
      {trouble && <span class="lost">{trouble}</span>}
    </>
  )
}

export function HowItIsUsual({ name, row, change }: { name: string; row: RoomRowRead; change: (row: Partial<RoomRow>) => void }) {
  const group = `usual-${rowKey(row.target)}`
  return (
    <tr class="corow">
      <td colSpan={LINE_WIDTH}>
        <fieldset class="panel" aria-label={`Usual brightness of ${name}`}>
          <b class="wide">Usual brightness of {name}</b>
          <label class="lab wide">
            <input type="radio" name={group} checked={!row.usual_by_hcl} onChange={() => change({ usual_by_hcl: false })} /> a number
          </label>
          <label class="lab wide">
            <input type="radio" name={group} checked={row.usual_by_hcl} onChange={() => change({ usual_by_hcl: true })} /> by&nbsp;HCL
            <span class="how">comes on at what the schedule says at that minute, then follows it until somebody sets it by hand</span>
          </label>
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
