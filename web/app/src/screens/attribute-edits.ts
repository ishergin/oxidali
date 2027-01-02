import type { WriteAttributesRequest } from '../api/types.js'
import { type NumberRange, type Typed, typedOptional } from '../typed.js'
import { type DraftKind, fieldDraft } from './draft-flow.js'

export type AttributeField = keyof WriteAttributesRequest
export type AttributeEdits = Partial<Record<AttributeField, string>>

export const ATTRIBUTE_EDITS: DraftKind<AttributeEdits> = {
  ...fieldDraft<Record<AttributeField, string>>(),
  isEmpty: (edits) => Object.values(edits).every((typed) => typed === ''),
}

export function typedAttribute(raw: string, range: NumberRange): Typed<string> {
  const typed = typedOptional(raw, range)
  return 'refusal' in typed ? typed : { value: typed.value === null ? '' : String(typed.value) }
}

const entriesOf = (edits: AttributeEdits) => Object.entries(edits) as [AttributeField, string][]

export const attributesToSave = (edits: AttributeEdits, held: (field: AttributeField) => string): AttributeEdits =>
  Object.fromEntries(entriesOf(edits).filter(([field, typed]) => typed !== held(field)))

export function attributeRequest(edits: AttributeEdits): { body: WriteAttributesRequest } | { why: string } {
  const body: WriteAttributesRequest = {}
  for (const [field, typed] of entriesOf(edits)) {
    if (typed === '') continue
    const value = Number(typed)
    if (!Number.isFinite(value)) return { why: `${field}: not a number` }
    body[field] = value
  }
  const { tc_coolest_mirek: cool, tc_warmest_mirek: warm, min_level: min, max_level: max } = body
  if (cool != null && warm != null && cool > warm) return { why: 'Tc limits: cool end above warm end' }
  if (min != null && max != null && min > max) return { why: 'Arc levels: min above max' }
  return { body }
}
