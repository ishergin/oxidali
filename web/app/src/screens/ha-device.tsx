import { api } from '../api/client'
import type { HaDevice } from '../api/types'
import { SelChip } from '../components/ui'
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
    <span class="hadev" title={reason ?? undefined}>
      {haDeviceChoices(cluster).map((c) => (
        <SelChip
          key={c.value}
          on={value === c.value}
          disabled={locked || reason !== null}
          onClick={() => {
            if (c.value !== value) onPick(c.value)
          }}
        >
          {c.label}
        </SelChip>
      ))}
    </span>
  )
}
