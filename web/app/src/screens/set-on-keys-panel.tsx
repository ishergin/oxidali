import { api } from '../api/client'
import { ADAPTER } from '../format'
import { RECONCILE_MS, useLive } from '../hooks'
import { useLights } from './key-names'
import { type KeyReads, readSetOnKeys, setOnKeys, unreadText } from './set-on-keys'

const KEY_EVENTS: ReadonlySet<string> = new Set(['InputDeviceChangedEvent', 'KeyActionsChangedEvent', 'DropNotice'])

const reads: KeyReads = {
  device: (short) => api.inputDevice(ADAPTER, short),
  mode: async (short) => {
    const { mode, settings } = await api.buttonSettings(ADAPTER, short)
    return { works: mode, wiring: settings?.port_mode ?? null }
  },
  keys: async (short) => (await api.keys(ADAPTER, short)).keys,
}

export function SetOnKeys() {
  const lights = useLights()
  const { data } = useLive(async () => readSetOnKeys((await api.inputDevices(ADAPTER)).input_devices, reads), ['input'], {
    intervalMs: RECONCILE_MS,
    onEvent: (event) => !KEY_EVENTS.has(event.type),
  })
  const keys = data && setOnKeys(data.devices, lights.names)
  const unread = data && unreadText(data.unread)
  return (
    <div class="panel">
      <h2>Set on keys</h2>
      {keys?.length === 0 && !unread && <div class="pempty">No action is set on a key.</div>}
      {keys === null && <div class="pempty">Loading…</div>}
      {keys?.map(({ short, key, does }) => (
        <a class="rrow" key={key} href={`#/input-devices/${short}/keys`}>
          <span class="rbody">
            <span class="n">{key}</span>
            <span class="t">{does}</span>
          </span>
        </a>
      ))}
      {unread && <div class="pempty">{unread}</div>}
    </div>
  )
}
