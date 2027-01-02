import { api } from '../api/client'
import type { HaDevice } from '../api/types'
import { Chips } from '../components/chips'
import { choicesOf } from '../components/options'
import { RECONCILE_MS, useLive } from '../hooks'
import { haDeviceChoices, haDeviceReason } from './ha-device-view'

async function readClusterDevice() {
  const settings = await api.homeAssistantSettings()
  return { device: settings.cluster_device }
}

export function useClusterDevice(): string | null | undefined {
  const { data } = useLive(readClusterDevice, [], { intervalMs: RECONCILE_MS })
  return data?.device
}

export function HaDeviceChoice({
  value,
  cluster,
  locked,
  onPick,
}: {
  value: HaDevice | undefined
  cluster: string | null | undefined
  locked?: boolean
  onPick: (next: HaDevice) => void
}) {
  const reason = haDeviceReason(cluster)
  return (
    <Chips
      label="Home Assistant device"
      choices={choicesOf(haDeviceChoices(cluster))}
      on={value ?? null}
      disabled={locked}
      blocked={() => reason}
      pick={onPick}
    />
  )
}
