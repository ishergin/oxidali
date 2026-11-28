import type { ClusterNodePart, ClusterRecordItem } from '../api/types.js'

export interface Timed<T> {
  at: number
  value: T
}

export interface StateRefresh {
  channels: Timed<ClusterRecordItem[]> | null
  parts: Record<number, Timed<ClusterNodePart[]>>
}

export const NO_REFRESH: StateRefresh = { channels: null, parts: {} }

export interface ChannelWorld {
  at: number
  records: { channel: ClusterRecordItem[]; scene: ClusterRecordItem[] }
  own: { channel: ClusterNodePart[]; scene: ClusterNodePart[] }
  all: { channel: ClusterNodePart[]; scene: ClusterNodePart[] }
  unread: { channel: number[]; scene: number[] }
}

function newer<T>(now: Timed<T> | null | undefined, got: Timed<T>): Timed<T> {
  return now && now.at > got.at ? now : got
}

export function addRefresh(
  now: StateRefresh,
  channels: Timed<ClusterRecordItem[]> | null,
  parts: Record<number, Timed<ClusterNodePart[]>>,
): StateRefresh {
  const merged = { ...now.parts }
  for (const [node, read] of Object.entries(parts)) merged[Number(node)] = newer(merged[Number(node)], read)
  return { channels: channels ? newer(now.channels, channels) : now.channels, parts: merged }
}

export function withRefresh<W extends ChannelWorld>(world: W, refresh: StateRefresh, me: number): W {
  const channel = refresh.channels && refresh.channels.at > world.at ? refresh.channels.value : world.records.channel
  const fresh = Object.entries(refresh.parts)
    .filter(([, read]) => read.at > world.at)
    .map(([node, read]) => [Number(node), read.value] as const)
  if (channel === world.records.channel && fresh.length === 0) return world
  const moved = new Set(fresh.map(([node]) => node))
  const all = [...world.all.channel.filter((p) => !moved.has(p.node)), ...fresh.flatMap(([, parts]) => parts)].sort(
    (a, b) => a.node - b.node,
  )
  return {
    ...world,
    records: { ...world.records, channel },
    all: { ...world.all, channel: all },
    own: { ...world.own, channel: all.filter((p) => p.node === me) },
    unread: { ...world.unread, channel: world.unread.channel.filter((n) => !moved.has(n)) },
  }
}
