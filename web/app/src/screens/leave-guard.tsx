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
  const staysRef = useRef(stays)
  staysRef.current = stays
  const holds = unsaved !== null
  useEffect(() => {
    if (!holds) return ask(null)
    release.current = holdRoute({ ask: (go) => ask({ go }), stays: (to) => staysRef.current(to) })
    return () => release.current()
  }, [holds])
  const leave = () => {
    release.current()
    ask(null)
    discard()
    asked?.go()
  }
  const askFirst: AskToLeave = (go) => (holds ? ask({ go }) : go())
  return [askFirst, asked && holds && <LeaveBar what={unsaved} stay={() => ask(null)} leave={leave} />]
}
