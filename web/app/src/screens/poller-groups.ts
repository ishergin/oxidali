import type { AttributeGroup } from '../api/types.js'

export const POLLER_GROUP_LABEL: Record<AttributeGroup, string> = {
  runtime_status: 'Runtime status',
  common_102: 'Common (102)',
  dt8_color: 'DT8 colour',
  dt6_led: 'DT6 LED',
  groups: 'Groups',
  scenes: 'Scenes',
  extended: 'Extended',
  dt7_switching: 'DT7 switching',
}

export const POLLER_GROUPS = Object.keys(POLLER_GROUP_LABEL) as AttributeGroup[]

export function withGroupToggled<G extends string>(
  selected: readonly G[],
  group: G,
  shown: readonly G[],
): G[] {
  if (selected.includes(group)) return selected.filter((g) => g !== group)
  const unshown = selected.filter((g) => !shown.includes(g))
  return [...shown.filter((g) => g === group || selected.includes(g)), ...unshown]
}
