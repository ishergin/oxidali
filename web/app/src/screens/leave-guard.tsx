import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'

import { type AskToLeave, holdRoute } from '../router'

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

export function useLeaveGuard(unsaved: string | null, discard: () => void): [AskToLeave, ComponentChildren] {
  const [asked, ask] = useState<{ go: () => void } | null>(null)
  const holds = unsaved !== null
  useEffect(() => {
    holdRoute(holds ? (go) => ask({ go }) : null)
    if (!holds) ask(null)
    return () => holdRoute(null)
  }, [holds])
  const leave = () => {
    holdRoute(null)
    ask(null)
    discard()
    asked?.go()
  }
  const askFirst: AskToLeave = (go) => (holds ? ask({ go }) : go())
  return [askFirst, asked && holds && <LeaveBar what={unsaved} stay={() => ask(null)} leave={leave} />]
}
