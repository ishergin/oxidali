export interface Tap<K> {
  armed: K | null
  act: boolean
}

export const DOUBLE_CLICK_MS = 500

export function nextTap<K>(armed: K | null, key: K, sinceTapMs = Number.POSITIVE_INFINITY): Tap<K> {
  return armed === key && sinceTapMs > DOUBLE_CLICK_MS ? { armed: null, act: true } : { armed: key, act: false }
}

export function tapLabel(word: string, armed: boolean): string {
  return armed ? 'Sure?' : word
}
