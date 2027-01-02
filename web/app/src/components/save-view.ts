const DOING = { Save: 'Saving…', Apply: 'Applying…', Add: 'Adding…', Change: 'Changing…' }

export type SaveWord = keyof typeof DOING

export interface SaveDoors {
  unsaved: boolean
  closed: boolean
}

export const doorsOf = (isDrafted: boolean, isBlocked: boolean): SaveDoors => ({ unsaved: isDrafted, closed: !isDrafted || isBlocked })

export interface SaveView {
  isDiscardOpen: boolean
  isSaveOpen: boolean
  label: string
}

export function saveView({ unsaved, closed }: SaveDoors, busy: boolean, word: SaveWord, count: number): SaveView {
  const label = busy ? DOING[word] : count > 0 ? `${word} (${count})` : word
  return { isDiscardOpen: unsaved && !busy, isSaveOpen: !closed && !busy, label }
}
