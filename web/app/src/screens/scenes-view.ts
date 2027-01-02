import type { SceneMatrixRow, SceneRowState } from '../api/types.js'
import { LEVEL_MAX } from '../format.js'
import { sameValue } from './field-edits.js'

export const DEFAULT_SCENE_LEVEL = 254
export const DEFAULT_SCENE_CCT_K = 3000

export type ColourMode = 'cct' | 'rgb' | 'rgbwaf' | 'xy'

export type RowEdit = Partial<SceneRowState>
export type RowEdits = ReadonlyMap<number, RowEdit>

type HeldRow = Pick<SceneMatrixRow, 'virtual_lamp_id' | 'desired'>

const EDITABLE_ROW_FIELDS = [
  'included',
  'power',
  'level',
  'color_mode',
  'color_temperature_kelvin',
  'xy',
  'rgb',
  'waf',
] as const

export function mergedDesired(row: HeldRow, edit: RowEdit | undefined): SceneRowState {
  return { ...row.desired, ...edit }
}

function isHeld(row: HeldRow, edit: RowEdit): boolean {
  const merged = mergedDesired(row, edit)
  return EDITABLE_ROW_FIELDS.every((field) => sameValue(merged[field] ?? null, row.desired[field] ?? null))
}

export const withRowEdit = (edits: RowEdits, lamp: number, patch: RowEdit): RowEdits =>
  new Map([...edits, [lamp, { ...edits.get(lamp), ...patch }]])

export function rowsToSave(edits: RowEdits, rows: readonly HeldRow[]): RowEdits {
  const held = new Map(rows.map((row) => [row.virtual_lamp_id, row]))
  return new Map(
    [...edits].filter(([lamp, edit]) => {
      const row = held.get(lamp)
      return !row || !isHeld(row, edit)
    }),
  )
}

export function typedLevel(raw: string): number | null {
  const text = raw.trim()
  const typed = Number(text)
  return text === '' || !Number.isFinite(typed) ? null : Math.min(LEVEL_MAX, Math.max(0, Math.round(typed)))
}

export function withColourMode(row: SceneRowState, color_mode: ColourMode | null): RowEdit {
  const rgb = row.rgb ?? { r: 0, g: 0, b: 0 }
  switch (color_mode) {
    case null:
      return { color_mode }
    case 'cct':
      return { color_mode, color_temperature_kelvin: row.color_temperature_kelvin ?? DEFAULT_SCENE_CCT_K }
    case 'rgb':
      return { color_mode, rgb }
    case 'rgbwaf':
      return { color_mode, rgb, waf: row.waf ?? { w: 0, a: 0, f: 0 } }
    case 'xy':
      return { color_mode, xy: row.xy ?? { x: 0, y: 0 } }
  }
}

function colourOf(row: SceneRowState): RowEdit & { rgbwaf?: object } {
  const { color_mode, color_temperature_kelvin, rgb, waf, xy } = row
  if (color_mode === 'cct' && color_temperature_kelvin != null) return { color_mode, color_temperature_kelvin }
  if (color_mode === 'rgb' && rgb != null) return { color_mode, rgb }
  if (color_mode === 'rgbwaf' && rgb != null && waf != null) {
    return { color_mode, rgbwaf: { r: rgb.r, g: rgb.g, b: rgb.b, w: waf.w, a: waf.a, f: waf.f } }
  }
  return color_mode === 'xy' && xy != null ? { color_mode, xy } : {}
}

export function rowRequest(row: SceneRowState): Partial<SceneRowState> {
  if (!row.included) return { included: false }
  return { included: true, power: 'on', level: row.level ?? DEFAULT_SCENE_LEVEL, ...colourOf(row) }
}
