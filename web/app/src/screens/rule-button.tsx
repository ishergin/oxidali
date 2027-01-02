import { useState } from 'preact/hooks'
import { RemoveRow } from '../components/remove-row'
import { nav } from '../router'
import { type RuleTarget, handOffRule, ruleAddress, ruleSkeleton } from '../rule-handoff'
import { notify } from '../toast'

export function RuleButton({ target, name }: { target: RuleTarget; name: string }) {
  const [open, setOpen] = useState(false)
  const address = ruleAddress(target)
  if (!open)
    return (
      <button class="btn sm ghost" title={address} onClick={(e) => { e.stopPropagation(); setOpen(true) }}>
        Use in a rule
      </button>
    )
  const copy = () => {
    navigator.clipboard
      ?.writeText(address)
      .then(() => notify('Use in a rule', 'succeeded', `${address} copied`))
      .catch(() => notify('Use in a rule', 'failed', 'The clipboard refused; select the address and copy it.'))
  }
  const write = () => {
    handOffRule(ruleSkeleton(target, name))
    nav('/rules')
  }
  return (
    <span class="rulepop" onClick={(e) => e.stopPropagation()}>
      <code>{address}</code>
      <button class="btn sm" onClick={copy}>Copy</button>
      <button class="btn sm primary" onClick={write}>Write a rule</button>
      <RemoveRow label="Close" remove={() => setOpen(false)} />
    </span>
  )
}
