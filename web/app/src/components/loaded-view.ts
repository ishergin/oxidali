export type Reading =
  | { kind: 'loading'; text: string }
  | { kind: 'failed'; text: string }
  | { kind: 'read'; stale: string | null }

const sentence = (text: string) => text.charAt(0).toUpperCase() + text.slice(1)

export function notYetText(what: string, error: string | null): string {
  return error === null ? `Loading ${what}…` : `${sentence(what)} could not be read: ${error}`
}

export function readingOf(what: string, isRead: boolean, error: string | null): Reading {
  if (!isRead) return { kind: error === null ? 'loading' : 'failed', text: notYetText(what, error) }
  return { kind: 'read', stale: error === null ? null : `${sentence(what)} could not be read again: ${error}. What is here was read before.` }
}
