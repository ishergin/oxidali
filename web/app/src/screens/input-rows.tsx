import { useState } from 'preact/hooks'

import type { ReadValue } from '../api/types'
import { api } from '../api/client'
import { TriSwitch } from '../components/switch'
import { ADAPTER, ago } from '../format'
import { lastWrites } from '../last-write'
import { runOp } from '../toast'

function Prov({ v }: { v: ReadValue<unknown> | undefined }) {
  if (v?.read_at_ms != null) {
    return (
      <span class="src readback">
        <span class="dot" />
        read · {ago(v.read_at_ms)}
      </span>
    )
  }
  if (v?.value != null) {
    return (
      <span class="src stored">
        <span class="dot" />
        stored
      </span>
    )
  }
  return (
    <span class="src stale">
      <span class="dot" />
      never read
    </span>
  )
}

export function Row({
  k,
  title,
  hint,
  controls,
  below,
  children,
  prov,
}: {
  k: string
  title?: string
  hint?: string
  controls?: boolean
  below?: boolean
  children: preact.ComponentChildren
  prov?: ReadValue<unknown> | null
}) {
  const sourced = prov !== undefined
  const shape = below ? (sourced ? ' below' : ' below bare') : controls ? ' controls' : ''
  return (
    <div class={`attr${shape}${controls && sourced ? ' srccol' : ''}`}>
      <span class="k" title={title}>
        {k}
        {hint && <span class="rowhint">{hint}</span>}
      </span>
      <span class="v">{children}</span>
      {sourced ? <Prov v={prov ?? undefined} /> : !below && !controls && <span />}
    </div>
  )
}

const APPLICATION_CONTROLLER_TITLE =
  "103 §9.9.1 — this unit drives gear by itself. Switched off (DISABLE APPLICATION CONTROLLER) it sends no forward frames, still answers queries, and its instances keep sending events. Kept in the device's NVM; proved by status bit 3. While it is on it answers the redundancy probe, so a standby controller sees the bus as owned."

export function ApplicationControllerRow({
  short,
  active,
  redundancyPeer,
  reload,
}: {
  short: number
  active: boolean | null
  redundancyPeer: boolean
  reload: () => void
}) {
  const [stamp] = useState(lastWrites)
  if (redundancyPeer) {
    return (
      <Row
        k="Application controller"
        title="This unit is the redundancy peer. Its application controller is switched by the role handover in Redundancy, never from here."
      >
        <span class="faint">switched by redundancy handover</span>
      </Row>
    )
  }
  const set = (enabled: boolean) =>
    void runOp('application controller', () => api.setInputApplicationController(ADAPTER, short, enabled), stamp('active')).then(reload)
  return (
    <Row
      k="Application controller"
      title={APPLICATION_CONTROLLER_TITLE}
      prov={active === null ? null : undefined}
    >
      <TriSwitch label="Application controller" on={active} set={set} />
    </Row>
  )
}
