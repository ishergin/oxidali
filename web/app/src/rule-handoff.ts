export type RuleTarget =
  | { kind: 'channel'; number: number }
  | { kind: 'scene'; number: number }
  | { kind: 'lamp'; node: number; lamp: number; adapter: number }
  | { kind: 'input'; node: number; device: number; instance: number; adapter: number; type?: string | null }

export const DEFAULT_ADAPTER = 0
const HEADER = '# from Control → Cluster'
const ACTION = '  do   log("TODO")'
const NAME_GAP = '  '

function adapterTail(adapter: number): string {
  return adapter === DEFAULT_ADAPTER ? '' : `, adapter=${adapter}`
}

export function ruleAddress(t: RuleTarget): string {
  switch (t.kind) {
    case 'channel':
      return `cluster.channel(${t.number})`
    case 'scene':
      return `cluster.scene(${t.number})`
    case 'lamp':
      return `cluster.lamp(${t.node}, ${t.lamp}${adapterTail(t.adapter)})`
    case 'input':
      return `cluster.input(${t.node}, ${t.device}, ${t.instance}${adapterTail(t.adapter)})`
  }
}

const TRIGGER: Record<RuleTarget['kind'], string> = {
  channel: 'becomes any_on',
  scene: 'recalled',
  lamp: 'turns on',
  input: 'is short_press',
}

const INPUT_TRIGGER: Record<string, string> = {
  occupancy: ' becomes occupied',
  light_sensor: '.light crosses above 400',
  absolute_input: '.position changes',
}

function triggerOf(t: RuleTarget): string {
  if (t.kind === 'input' && t.type && t.type in INPUT_TRIGGER) return INPUT_TRIGGER[t.type]
  return ` ${TRIGGER[t.kind]}`
}

export function commentName(name: string): string {
  return name.replace(/\s+/g, ' ').trim()
}

function nameComment(name: string): string {
  const text = commentName(name)
  return text === '' ? '' : `${NAME_GAP}# ${text}`
}

function titleOf(name: string): string {
  return name.replace(/["\\\n]/g, ' ').replace(/\s+/g, ' ').trim()
}

export function keyRuleSkeleton(short: number, instance: number, gesture: string, name: string): string {
  const when = `  when input(dev=${short}, inst=${instance}) is ${gesture}`
  return [`rule "${titleOf(name)}" {`, when, ACTION, '}', ''].join('\n')
}

export function ruleSkeleton(t: RuleTarget, name: string): string {
  const address = ruleAddress(t)
  const title = titleOf(name) || address
  const when = `  when ${address}${triggerOf(t)}${nameComment(name)}`
  return [HEADER, `rule "${title}" {`, when, ACTION, '}', ''].join('\n')
}

let pending: string | null = null

export function handOffRule(skeleton: string): void {
  pending = skeleton
}

export function takeRuleHandoff(): string | null {
  const out = pending
  pending = null
  return out
}
