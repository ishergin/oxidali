import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'

import { type AskToLeave, type Hold, staysNowhere } from '../route-hold'
import { holdRoute } from '../router'

export const SETTINGS_DRAFT = 'A change to the settings'

function LeaveBar({ what, stay, leave }: { what: string; stay: () => void; leave: () => void }) {
  const first = useRef<HTMLButtonElement>(null)
  useEffect(() => first.current?.focus(), [])
  return (
    <div class="footer-bar" role="alertdialog" aria-label="Not saved">
      <span class="n">{what} is not saved.</span>
      <span class="footacts">
        <button class="btn" ref={first} onClick={stay}>
          Stay
        </button>
        <button class="btn danger" onClick={leave}>
          Leave without saving
        </button>
      </span>
    </div>
  )
}

export function useLeaveGuard(
  unsaved: string | null,
  discard: () => void,
  stays: Hold['stays'] = staysNowhere,
): [AskToLeave, ComponentChildren] {
  const [asked, ask] = useState<{ go: () => void } | null>(null)
  const release = useRef<() => void>(() => undefined)
  const held = useRef({ stays, discard })
  held.current = { stays, discard }
  const holds = unsaved !== null
  useEffect(() => {
    if (!holds) return ask(null)
    release.current = holdRoute({ ask: (go) => ask({ go }), stays: (to) => held.current.stays(to), drop: () => held.current.discard() })
    return () => release.current()
  }, [holds])
  const leave = () => {
    ask(null)
    asked?.go()
  }
  const dropAnd = (go: () => void) => () => {
    release.current()
    discard()
    go()
  }
  const askFirst: AskToLeave = (go) => (holds ? ask({ go: dropAnd(go) }) : go())
  return [askFirst, asked && holds && <LeaveBar what={unsaved} stay={() => ask(null)} leave={leave} />]
}
