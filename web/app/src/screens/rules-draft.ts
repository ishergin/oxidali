import type { RulesDocument } from '../api/types.js'
import type { DraftKind } from './draft-flow.js'

export type RulesBase = Pick<RulesDocument, 'revision' | 'source'>

export interface RulesDraft {
  text: string
  base: RulesBase
}

const baseOf = ({ revision, source }: RulesBase): RulesBase => ({ revision, source })

export const RULES_DRAFT: DraftKind<RulesDraft | null> = {
  none: null,
  isEmpty: (draft) => draft === null,
  settled: (now, sent) => (!now || !sent || now.text === sent.text ? null : { ...now, base: { ...now.base, source: sent.text } }),
}

export const typedRules = (now: RulesDraft | null, text: string, latest: RulesBase): RulesDraft => ({
  text,
  base: now?.base ?? baseOf(latest),
})

export const onBase = (now: RulesDraft | null, base: RulesBase) => now && { ...now, base: baseOf(base) }

export function rulesToSave(now: RulesDraft | null, latest: RulesBase): RulesDraft | null {
  if (!now || now.text === latest.source) return null
  const isSameText = latest.source === now.base.source && latest.revision > now.base.revision
  return isSameText ? onBase(now, latest) : now
}

export const isOvertaken = (now: RulesDraft | null, latest: RulesBase, isSaving: boolean) =>
  !isSaving && now !== null && latest.revision > now.base.revision && latest.source !== now.base.source

export type PutOutcome = 'saved' | 'conflict' | 'failed'

export interface PutPorts {
  put: (revision: number) => Promise<PutOutcome>
  read: () => Promise<RulesBase>
}

export async function putOnBase(base: RulesBase, { put, read }: PutPorts): Promise<PutOutcome> {
  const outcome = await put(base.revision)
  if (outcome !== 'conflict') return outcome
  const latest = await read()
  return latest.source === base.source ? put(latest.revision) : 'conflict'
}
