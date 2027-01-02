import { Card } from '../components/ui'
import { useLights } from './key-names'
import { hasWork } from './key-view'
import { setOnKeys, unreadText } from './set-on-keys'
import { useWallKeys } from './wall-keys'

export function SetOnKeys() {
  const lights = useLights()
  const { data } = useWallKeys(['input'], hasWork)
  const keys = data && setOnKeys(data.devices, lights.names)
  const unread = data && unreadText(data.unread)
  return (
    <Card title="Set on keys">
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
    </Card>
  )
}
