import { Loaded } from '../components/loaded'
import { Card } from '../components/ui'
import { useLights } from './key-names'
import { hasWork } from './key-view'
import { setOnKeys, unreadText } from './set-on-keys'
import { useWallKeys } from './wall-keys'

export function SetOnKeys() {
  const lights = useLights()
  const { data, error } = useWallKeys(['input'], hasWork)
  const keys = data && setOnKeys(data.devices, lights.names)
  const unread = data && unreadText(data.unread)
  return (
    <Card title="Set on keys">
      {keys?.length === 0 && !unread && <div class="empty">No action is set on a key.</div>}
      {keys === null && <Loaded what="the keys" data={keys} error={error} />}
      {keys?.map(({ short, key, does }) => (
        <a class="rrow" key={key} href={`#/input-devices/${short}/keys`}>
          <span class="rbody">
            <span class="n">{key}</span>
            <span class="t">{does}</span>
          </span>
        </a>
      ))}
      {unread && <div class="empty">{unread}</div>}
    </Card>
  )
}
