import { api } from '../api/client'
import { ADAPTER } from '../format'
import { runOp } from '../toast'

const WHAT_IT_READS =
  'Re-read every control device on the segment. Table 14/15 bytes are volatile and never persisted, so they are blank after a reboot until this runs.'

export function ScanInputs({ main, done }: { main?: boolean; done: () => Promise<unknown> }) {
  return (
    <button
      type="button"
      class={main ? 'btn primary' : 'btn'}
      title={WHAT_IT_READS}
      onClick={() => void runOp('input scan', () => api.scanInputDevices(ADAPTER)).then(done)}
    >
      ⌕ Scan
    </button>
  )
}
