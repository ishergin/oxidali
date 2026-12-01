import type { HaDevice } from '../api/types.js'

export const NO_CLUSTER_DEVICE = 'No cluster device: the cluster is off or unnamed on this node.'

export const READING_CLUSTER_DEVICE = 'Reading the cluster device…'

export const HA_DEVICE_HINT = 'where Home Assistant shows the entity — under this controller’s device or under the cluster’s.'

export interface HaDeviceChoice {
  value: HaDevice
  label: string
}

export function haDeviceChoices(cluster: string | null | undefined): HaDeviceChoice[] {
  return [
    { value: 'controller', label: 'Controller' },
    { value: 'cluster', label: cluster ? `Cluster “${cluster}”` : 'Cluster' },
  ]
}

export function haDeviceReason(cluster: string | null | undefined): string | null {
  if (cluster === undefined) return READING_CLUSTER_DEVICE
  return cluster === null ? NO_CLUSTER_DEVICE : null
}

export function haDeviceShown(cluster: string | null | undefined, stored: readonly (HaDevice | undefined)[]): boolean {
  return (cluster !== undefined && cluster !== null) || stored.includes('cluster')
}
