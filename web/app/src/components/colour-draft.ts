import type { RuntimeState, TargetStateRequest } from '../api/types.js'
import type { Typed } from '../typed.js'

export type RgbwafChannel = 'r' | 'g' | 'b' | 'w' | 'a' | 'f'
export type Channels = Readonly<Record<RgbwafChannel, number>>

export const RGB_CHANNELS: readonly RgbwafChannel[] = ['r', 'g', 'b']
export const RGBWAF_CHANNELS: readonly RgbwafChannel[] = [...RGB_CHANNELS, 'w', 'a', 'f']

export interface ColourDraft {
  isTyping: boolean
  values: Channels | null
  refused: Readonly<Partial<Record<RgbwafChannel, number>>>
}

export const NO_COLOUR: ColourDraft = { isTyping: false, values: null, refused: {} }

export function colourHeld({ rgb, waf }: Pick<RuntimeState, 'rgb' | 'waf'>): Channels {
  return { r: rgb?.r ?? 0, g: rgb?.g ?? 0, b: rgb?.b ?? 0, w: waf?.w ?? 0, a: waf?.a ?? 0, f: waf?.f ?? 0 }
}

export const colourShown = (draft: ColourDraft, held: Channels): Channels => draft.values ?? held

export const typing = (draft: ColourDraft): ColourDraft => ({ ...draft, isTyping: true })

export function typedChannel(draft: ColourDraft, held: Channels, channel: RgbwafChannel, typed: Typed<number> | null): ColourDraft {
  const shown = colourShown(draft, held)
  const { [channel]: _, ...others } = draft.refused
  if (typed === null) return { ...draft, isTyping: false, refused: others }
  if ('refusal' in typed) return { ...draft, isTyping: false, refused: { ...others, [channel]: shown[channel] } }
  return { isTyping: false, values: { ...shown, [channel]: typed.value }, refused: others }
}

function isRefused({ refused }: ColourDraft, shown: Channels): boolean {
  return RGBWAF_CHANNELS.some((channel) => refused[channel] === shown[channel])
}

export function colourToSend(draft: ColourDraft, held: Channels, isSix: boolean): TargetStateRequest | null {
  if (draft.values === null || isRefused(draft, colourShown(draft, held))) return null
  const { r, g, b, w, a, f } = draft.values
  return isSix ? { color_mode: 'rgbwaf', rgbwaf: { r, g, b, w, a, f } } : { color_mode: 'rgb', rgb: { r, g, b } }
}

export const isSetOpen = (draft: ColourDraft, held: Channels, isSix: boolean): boolean =>
  draft.isTyping || colourToSend(draft, held, isSix) !== null
