export type Reading =
  | { kind: 'loading'; text: string }
  | { kind: 'failed'; text: string }
  | { kind: 'read'; stale: string | null }

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)

export function readingOf(what: string, isRead: boolean, error: string | null): Reading {
  if (!isRead && error === null) return { kind: 'loading', text: `Loading ${what}…` }
  if (!isRead) return { kind: 'failed', text: `${sentence(what)} could not be read: ${error}` }
  return { kind: 'read', stale: error === null ? null : `${sentence(what)} could not be read again: ${error}. What is here was read before.` }
}
