import { useEffect, useRef, useState } from 'preact/hooks'

import type { InputButton, OperationAccepted } from '../api/types'
import { whyNotDone } from '../toast'
import { askBlock, mayBeAsked, type Reading, readingLine } from './button-reads'

export function useButtonReading(
  short: number,
  button: InputButton | undefined,
  start: () => Promise<OperationAccepted>,
  reload: () => Promise<unknown>,
): { reading: Reading; read: () => void } {
  const [reading, setReading] = useState<Reading>('idle')
  const turn = useRef(0)
  const askable = mayBeAsked(button)
  const read = async () => {
    const mine = ++turn.current
    setReading('asking')
    const failed = await whyNotDone(start)
    if (turn.current !== mine) return
    await reload()
    if (turn.current === mine) setReading(failed === null ? 'idle' : { failed })
  }
  useEffect(() => {
    if (askable) void read()
    return () => {
      turn.current++
      setReading('idle')
    }
  }, [short, askable, button?.identity.serial])
  return { reading, read: () => void read() }
}

export function ReadAgain({ button, reading, title, read }: { button: InputButton | undefined; reading: Reading; title: string; read: () => void }) {
  const block = askBlock(button)
  return (
    <button class="btn sm" disabled={reading === 'asking' || block !== null} title={block ?? title} onClick={read}>
      Read again
    </button>
  )
}

export function ReadFoot({ readAt, ...asked }: { readAt: number | null; button: InputButton | undefined; reading: Reading; title: string; read: () => void }) {
  return (
    <div class="foot">
      <span aria-live="polite">{readingLine(asked.reading, readAt)}</span>
      <span class="spacer" />
      <ReadAgain {...asked} />
    </div>
  )
}
