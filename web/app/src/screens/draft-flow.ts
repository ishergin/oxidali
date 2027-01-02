import { sameValue, withoutSent } from './field-edits.js'

export interface DraftKind<D> {
  none: D
  isEmpty: (edits: D) => boolean
  settled: (now: D, sent: D) => D
}

export const TEXT_DRAFT: DraftKind<string | null> = {
  none: null,
  isEmpty: (text) => text === null,
  settled: (now, sent) => (now === sent ? null : now),
}

export const fieldDraft = <T extends object>(): DraftKind<Partial<T>> => ({
  none: {},
  isEmpty: (edits) => Object.keys(edits).length === 0,
  settled: (now, sent) => withoutSent<T>(now, sent) ?? {},
})

function leftOf<V>(now: V, sent: V): V | null {
  if (sameValue(now, sent)) return null
  const areRecords = [now, sent].every((value) => typeof value === 'object' && value !== null && !Array.isArray(value))
  return areRecords ? (withoutSent(now as object, sent as object) as V | null) : now
}

function entriesLeft<K, V>(now: ReadonlyMap<K, V>, sent: ReadonlyMap<K, V>): Map<K, V> {
  const left = new Map<K, V>()
  for (const [key, value] of now) {
    const before = sent.get(key)
    const kept = before === undefined ? value : leftOf(value, before)
    if (kept !== null) left.set(key, kept)
  }
  return left
}

export const entryDraft = <K, V>(): DraftKind<ReadonlyMap<K, V>> => ({
  none: new Map(),
  isEmpty: (edits) => edits.size === 0,
  settled: entriesLeft,
})

export interface DraftState<D> {
  edits: D
  sent: { edits: D } | null
}

export const edited = <D>(state: DraftState<D>, edits: D, pending: (edits: D) => D): DraftState<D> => ({
  ...state,
  edits: state.sent === null ? pending(edits) : edits,
})

export const sending = <D>({ edits }: DraftState<D>): DraftState<D> => ({ edits, sent: { edits } })

export const ended = <D>({ edits, sent }: DraftState<D>, kind: DraftKind<D>, isWritten: boolean): DraftState<D> => ({
  edits: isWritten && sent !== null ? kind.settled(edits, sent.edits) : edits,
  sent: null,
})

export interface SendPorts {
  send: () => Promise<boolean>
  reload: () => Promise<unknown>
  end: (isWritten: boolean) => void
}

export async function sendDraft({ send, reload, end }: SendPorts): Promise<boolean> {
  let isWritten = false
  try {
    isWritten = await send()
    if (isWritten) await reload()
    return isWritten
  } finally {
    end(isWritten)
  }
}
