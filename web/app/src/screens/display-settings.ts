import type { DisplayPage } from '../api/types.js'
import { notTaken, type Typed, typedNumber } from '../typed.js'
import { withGroupToggled } from './poller-groups.js'

export const DISPLAY_PAGES: readonly DisplayPage[] = ['summary', 'network', 'bus', 'activity']

export const SCREENSAVER_OFF_S = 0
export const SCREENSAVER_MIN_S = 10
export const SCREENSAVER_MAX_S = 86_400

export function typedScreensaver(raw: string): Typed<number> {
  const typed = typedNumber(raw, { min: SCREENSAVER_OFF_S, max: SCREENSAVER_MAX_S })
  const isTaken = 'value' in typed && (typed.value === SCREENSAVER_OFF_S || typed.value >= SCREENSAVER_MIN_S)
  return isTaken ? typed : notTaken(raw, `${SCREENSAVER_OFF_S} for never, or ${SCREENSAVER_MIN_S} to ${SCREENSAVER_MAX_S}`)
}

export function withPageToggled(pages: readonly DisplayPage[], page: DisplayPage): DisplayPage[] {
  return withGroupToggled(pages, page, DISPLAY_PAGES)
}
