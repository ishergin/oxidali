export type RuleTarget =
  | { kind: 'channel'; number: number }
  | { kind: 'scene'; number: number }
  | { kind: 'lamp'; node: number; lamp: number; adapter: number }
  | { kind: 'input'; node: number; device: number; instance: number; adapter: number; type?: string | null }

const DEFAULT_ADAPTER = 0
const HEADER = '# from Control → Cluster'
const ACTION = '  do   log("TODO")'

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

export function ruleSkeleton(t: RuleTarget, name: string): string {
  const address = ruleAddress(t)
  const title = name.replace(/["\\\n]/g, ' ').replace(/\s+/g, ' ').trim() || address
  return [HEADER, `rule "${title}" {`, `  when ${address}${triggerOf(t)}`, ACTION, '}', ''].join('\n')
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
