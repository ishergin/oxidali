import type { ClusterOwn, VirtualLamp, VirtualLampPatch } from '../api/types.js'

export const BASE_COLUMNS = 7
export const CLUSTER_COLUMNS = 2
export const HA_DEVICE_COLUMNS = 1
export const CLUSTER_LAMP_HINT = 'other nodes may command this lamp and use it in their rules.'

export function clusterNodeOf(own: ClusterOwn | null | undefined): number | null {
  return own && own.state !== 'off' ? own.node_number : null
}

export function lampColumns(node: number | null, haDevice: boolean): number {
  const cluster = node === null ? 0 : CLUSTER_COLUMNS
  return BASE_COLUMNS + cluster + (haDevice ? HA_DEVICE_COLUMNS : 0)
}

export function clusterLampPatch(lamp: VirtualLamp): VirtualLampPatch {
  return { cluster_lamp: !lamp.cluster_lamp }
}
