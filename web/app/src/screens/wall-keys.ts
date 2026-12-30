import { api } from '../api/client'
import { ADAPTER } from '../format'
import { RECONCILE_MS, useLive } from '../hooks'
import type { WsChannel } from '../api/ws'
import { type KeyReads, type Shown, readSetOnKeys } from './set-on-keys'

const KEY_EVENTS: ReadonlySet<string> = new Set(['InputDeviceChangedEvent', 'KeyActionsChangedEvent', 'RulesChangedEvent', 'DropNotice'])

export const keyReads: KeyReads = {
  device: (short) => api.inputDevice(ADAPTER, short),
  mode: async (short) => {
    const { mode, settings } = await api.buttonSettings(ADAPTER, short)
    return { works: mode, wiring: settings?.port_mode ?? null }
  },
  keys: async (short) => (await api.keys(ADAPTER, short)).keys,
}

export function useWallKeys(channels: WsChannel[], shown: Shown) {
  const read = async () => {
    const all = (await api.inputDevices(ADAPTER)).input_devices
    return { all, ...(await readSetOnKeys(all, keyReads, shown)) }
  }
  return useLive(read, channels, { intervalMs: RECONCILE_MS, onEvent: (event) => !KEY_EVENTS.has(event.type) })
}
