import type { ClusterOwn, VirtualLamp, VirtualLampPatch } from '../api/types.js'

export const BASE_COLUMNS = 7
export const CLUSTER_COLUMNS = 2
export const CLUSTER_LAMP_HINT = 'other nodes may command this lamp and use it in their rules.'

export function clusterNodeOf(own: ClusterOwn | null | undefined): number | null {
  return own && own.state !== 'off' ? own.node_number : null
}

export function lampColumns(node: number | null): number {
  return node === null ? BASE_COLUMNS : BASE_COLUMNS + CLUSTER_COLUMNS
}

export function clusterLampPatch(lamp: VirtualLamp): VirtualLampPatch {
  return { cluster_lamp: !lamp.cluster_lamp }
}
