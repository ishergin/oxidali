import type { RulesDocument, RulesParseResult } from '../api/types.js'

export type Check = { phase: 'idle' | 'checking' | 'failed' | 'done'; result: RulesParseResult | null }

export const NOT_CHECKED: Check = { phase: 'idle', result: null }
export const CHECK_FAILED: Check = { phase: 'failed', result: null }

export const checkingAgain = ({ result }: Check): Check => ({ phase: 'checking', result })
export const checked = (result: RulesParseResult): Check => ({ phase: 'done', result })

const ruleCount = (count: number) => `${count} rule${count === 1 ? '' : 's'}`

export function verdictOf(
  { phase, result }: Check,
  { diagnostic, rule_count }: Pick<RulesDocument, 'diagnostic' | 'rule_count'>,
): { cls: string; label: string } {
  if (phase === 'checking') return { cls: '', label: '… checking' }
  if (phase === 'failed') return { cls: '', label: 'not checked' }
  if (result && 'error' in result) return { cls: 'state-err', label: '✗ parse error' }
  if (result) return { cls: 'state-ok', label: `✓ ok · ${ruleCount(result.rules.length)}` }
  if (diagnostic) return { cls: 'state-err', label: '✗ document inactive' }
  return { cls: 'state-ok', label: `✓ ${ruleCount(rule_count)}` }
}

export type DryRun = { name: string; why: string } | { name: null; why: string }

export function dryRunOf(isDirty: boolean, opened: string | null, stored: readonly string[]): DryRun {
  if (isDirty) return { name: null, why: 'Save first: a dry run goes over the rule as the controller holds it' }
  const name = opened !== null && stored.includes(opened) ? opened : stored[0]
  if (name === undefined) return { name: null, why: 'The controller runs no rule of this document' }
  return { name, why: `Evaluate «${name}» on the controller without executing anything` }
}
