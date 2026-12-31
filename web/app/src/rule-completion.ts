import { pad2 } from './format.js'
import { lexLine, NEWLINE, QUOTE, type LineLexis, type StringSpan } from './rule-lexis.js'

export type NameKind = 'lamp' | 'group' | 'room' | 'master' | 'input' | 'schedule'

export const MAX_NAME_BYTES = 48
export const MAX_ROOM_NAME_BYTES = 64

export const SUGGEST_WIDTH_PX = 300
export const SUGGEST_MAX_HEIGHT_PX = 240

export const NAMES_FRESH_MS = 10_000

export interface NameCandidate {
  name: string
  id: number | null
}

export type RegistryNames = Record<NameKind, NameCandidate[]>

export interface RegistrySources {
  lamps: readonly { virtual_lamp_id: number; name: string }[] | null
  groups: readonly { group_id: number; name: string }[] | null
  rooms: readonly { id: number; name: string }[] | null
  masters: readonly { id: number; name: string }[] | null
  inputs: readonly { short_address: number; name: string | null }[] | null
  schedules: readonly { schedule_id: string }[] | null
}

export interface CompletionContext {
  kind: NameKind
  openAt: number
  caret: number
  closeAt: number | null
  prefix: string
}

export type Unwritable = 'quote' | 'line_break' | 'too_long'

export type ByIdReason = Unwritable | 'ambiguous'

export interface Suggestion {
  key: string
  name: string
  id: number | null
  text: string
  why: ByIdReason | null
}

export interface Edit {
  from: number
  to: number
  insert: string
}

export interface KeyInput {
  key: string
  keyCode: number
  shiftKey: boolean
  ctrlKey: boolean
  altKey: boolean
  metaKey: boolean
  isComposing: boolean
}

export type KeyAction =
  | { kind: 'open' }
  | { kind: 'move'; active: number }
  | { kind: 'accept' }
  | { kind: 'close' }

export interface CompletionList {
  context: CompletionContext
  active: number
}

export interface KeyTarget {
  active: number
  count: number
}

export interface PlacementInput {
  x: number
  lineTop: number
  lineHeight: number
  viewWidth: number
  viewHeight: number
}

export interface Placement {
  left: number
  width: number
  top: number | null
  bottom: number | null
  maxHeight: number
}

const OPEN_PAREN = '('
const MEMBER_DOT = '.'
const HCL_OBJECT = 'hcl'
const OPEN_CHORD_KEY = ' '
const IME_PROCESS_KEY_CODE = 229

const CALLS: ReadonlyMap<string, NameKind> = new Map([
  ['lamp', 'lamp'],
  ['group', 'group'],
  ['room', 'room'],
  ['master', 'master'],
  ['input', 'input'],
])

const HCL_SCHEDULE_VERBS: ReadonlySet<string> = new Set(['enable', 'disable'])

const AFTER_FIRST_ARGUMENT: ReadonlySet<string> = new Set([')', ','])

const IDENT_CHAR = /[A-Za-z0-9_]/
const WHITESPACE = /\s/
const LINE_BREAK = /[\r\n]/

const UTF8 = new TextEncoder()

const isIdentChar = (ch: string) => IDENT_CHAR.test(ch)
const isBlank = (ch: string) => ch !== NEWLINE && WHITESPACE.test(ch)

function lineStartOf(text: string, index: number): number {
  return index === 0 ? 0 : text.lastIndexOf(NEWLINE, index - 1) + 1
}

function lineEndOf(text: string, index: number): number {
  const end = text.indexOf(NEWLINE, index)
  return end < 0 ? text.length : end
}

function lastNonBlankBefore(text: string, lineStart: number, index: number): number {
  let i = index - 1
  while (i >= lineStart && isBlank(text[i])) i -= 1
  return i
}

function wordEndingAt(
  text: string,
  lineStart: number,
  end: number,
): { word: string; start: number } {
  let start = end + 1
  while (start - 1 >= lineStart && isIdentChar(text[start - 1])) start -= 1
  return { word: text.slice(start, end + 1), start }
}

function charAt(text: string, lineStart: number, index: number): string | null {
  return index >= lineStart ? text[index] : null
}

function calleeBefore(text: string, lineStart: number, openAt: number): NameKind | null {
  const paren = lastNonBlankBefore(text, lineStart, openAt)
  if (charAt(text, lineStart, paren) !== OPEN_PAREN) return null
  const callee = wordEndingAt(text, lineStart, lastNonBlankBefore(text, lineStart, paren))
  const call = CALLS.get(callee.word)
  if (call !== undefined) return call
  if (!HCL_SCHEDULE_VERBS.has(callee.word)) return null
  const dot = lastNonBlankBefore(text, lineStart, callee.start)
  if (charAt(text, lineStart, dot) !== MEMBER_DOT) return null
  const object = wordEndingAt(text, lineStart, lastNonBlankBefore(text, lineStart, dot))
  return object.word === HCL_OBJECT ? 'schedule' : null
}

function argumentClose(line: string, lexis: LineLexis, literal: StringSpan): number | null {
  const close = literal.close
  if (close === null || lexis.strings.at(-1)?.close === null) return null
  let i = close + 1
  while (i < line.length && isBlank(line[i])) i += 1
  if (i === line.length || i === lexis.comment) return close
  return AFTER_FIRST_ARGUMENT.has(line[i]) ? close : null
}

export function completionContext(text: string, caret: number): CompletionContext | null {
  if (caret < 0 || caret > text.length) return null
  const lineStart = lineStartOf(text, caret)
  const line = text.slice(lineStart, lineEndOf(text, caret))
  const at = caret - lineStart
  const lexis = lexLine(line)
  const literal = lexis.strings.find((s) => s.open < at && (s.close === null || at <= s.close))
  if (literal === undefined) return null
  const openAt = lineStart + literal.open
  const kind = calleeBefore(text, lineStart, openAt)
  if (kind === null) return null
  const close = argumentClose(line, lexis, literal)
  return {
    kind,
    openAt,
    caret,
    closeAt: close === null ? null : lineStart + close,
    prefix: text.slice(openAt + 1, caret),
  }
}

export function completionAt(
  text: string,
  selectionStart: number,
  selectionEnd: number,
): CompletionContext | null {
  return selectionStart === selectionEnd ? completionContext(text, selectionStart) : null
}

export function sameArgument(a: CompletionContext, b: CompletionContext): boolean {
  return a.kind === b.kind && a.openAt === b.openAt
}

export function listAfterInput(
  list: CompletionList | null,
  context: CompletionContext | null,
): { list: CompletionList | null; opening: boolean } {
  if (context === null) return { list: null, opening: false }
  return { list: { context, active: 0 }, opening: list === null }
}

export function listAfterCaret(
  list: CompletionList | null,
  context: CompletionContext | null,
): CompletionList | null {
  if (list === null || context === null || !sameArgument(context, list.context)) return null
  return context.caret === list.context.caret ? list : { context, active: list.active }
}

export function acceptable(list: CompletionList | null, context: CompletionContext | null): boolean {
  return list !== null && context !== null && sameArgument(context, list.context)
}

export function clampActive(active: number, count: number): number {
  return Math.min(active, Math.max(0, count - 1))
}

export function keyTarget(list: CompletionList | null, count: number, visible: boolean): KeyTarget | null {
  if (list === null) return null
  return { active: clampActive(list.active, count), count: visible ? count : 0 }
}

export function idTag(kind: NameKind, id: number | null): string | null {
  if (id === null) return null
  switch (kind) {
    case 'lamp':
      return `VL ${pad2(id)}`
    case 'group':
      return `G${id}`
    case 'room':
      return `R${id}`
    case 'master':
      return `M${id}`
    case 'input':
      return `SA ${pad2(id)}`
    case 'schedule':
      return null
  }
}

export function byIdHint(kind: NameKind, id: number): string {
  return kind === 'input' ? `input(${id}, …)` : `${kind}(${id})`
}

export function unwritable(name: string, most = MAX_NAME_BYTES): Unwritable | null {
  if (name.includes(QUOTE)) return 'quote'
  if (LINE_BREAK.test(name)) return 'line_break'
  if (UTF8.encode(name).length > most) return 'too_long'
  return null
}

function suggestionFor({ name, id }: NameCandidate, shared: boolean, most: number): Suggestion | null {
  const why = unwritable(name, most) ?? (shared ? 'ambiguous' : null)
  if (why === null) return { key: `name:${name}`, name, id, text: `${QUOTE}${name}${QUOTE}`, why }
  return id === null ? null : { key: `id:${id}`, name, id, text: String(id), why }
}

function nameCounts(candidates: readonly NameCandidate[]): Map<string, number> {
  const counts = new Map<string, number>()
  for (const { name } of candidates) counts.set(name, (counts.get(name) ?? 0) + 1)
  return counts
}

const fold = (s: string) => s.normalize('NFC').toLowerCase()

const compareText = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0)

const PREFIX_TIER = 0
const SUBSTRING_TIER = 1

interface Ranked {
  tier: number
  key: string
  suggestion: Suggestion
}

const NO_ID = -1

function byTierThenName(a: Ranked, b: Ranked): number {
  return (
    a.tier - b.tier ||
    compareText(a.key, b.key) ||
    compareText(a.suggestion.name, b.suggestion.name) ||
    (a.suggestion.id ?? NO_ID) - (b.suggestion.id ?? NO_ID)
  )
}

export function rankSuggestions(prefix: string, candidates: readonly NameCandidate[], most = MAX_NAME_BYTES): Suggestion[] {
  const query = fold(prefix)
  const counts = nameCounts(candidates)
  const ranked: Ranked[] = []
  for (const candidate of candidates) {
    if (candidate.name === '') continue
    const key = fold(candidate.name)
    const at = key.indexOf(query)
    const shared = (counts.get(candidate.name) ?? 0) > 1
    const suggestion = at < 0 ? null : suggestionFor(candidate, shared, most)
    if (suggestion !== null) {
      ranked.push({ tier: at === 0 ? PREFIX_TIER : SUBSTRING_TIER, key, suggestion })
    }
  }
  return ranked.sort(byTierThenName).map((r) => r.suggestion)
}

export function acceptEdit(context: CompletionContext, suggestion: Suggestion): Edit {
  const to = context.closeAt === null ? context.caret : context.closeAt + 1
  return { from: context.openAt, to, insert: suggestion.text }
}

export function applyEdit(text: string, edit: Edit): { text: string; caret: number } {
  return {
    text: text.slice(0, edit.from) + edit.insert + text.slice(edit.to),
    caret: edit.from + edit.insert.length,
  }
}

export function keyAction(key: KeyInput, list: KeyTarget | null): KeyAction | null {
  if (key.isComposing || key.keyCode === IME_PROCESS_KEY_CODE) return null
  if (key.altKey || key.metaKey || key.shiftKey) return null
  if (key.ctrlKey) return key.key === OPEN_CHORD_KEY && list === null ? { kind: 'open' } : null
  if (list === null || list.count === 0) return null
  switch (key.key) {
    case 'ArrowDown':
      return { kind: 'move', active: (list.active + 1) % list.count }
    case 'ArrowUp':
      return { kind: 'move', active: (list.active - 1 + list.count) % list.count }
    case 'Enter':
    case 'Tab':
      return { kind: 'accept' }
    case 'Escape':
      return { kind: 'close' }
    default:
      return null
  }
}

export function lineAt(text: string, index: number): { line: number; start: number } {
  let line = 0
  for (let i = 0; i < index; i += 1) if (text[i] === NEWLINE) line += 1
  return { line, start: lineStartOf(text, index) }
}

export function placeList(at: PlacementInput): Placement | null {
  const lineBottom = at.lineTop + at.lineHeight
  if (lineBottom <= 0 || at.lineTop >= at.viewHeight) return null
  const width = Math.min(SUGGEST_WIDTH_PX, at.viewWidth)
  const left = Math.max(0, Math.min(at.x, at.viewWidth - width))
  const below = at.viewHeight - lineBottom
  const above = at.lineTop
  if (below >= SUGGEST_MAX_HEIGHT_PX || below >= above) {
    const maxHeight = Math.min(SUGGEST_MAX_HEIGHT_PX, below)
    return { left, width, top: lineBottom, bottom: null, maxHeight }
  }
  const maxHeight = Math.min(SUGGEST_MAX_HEIGHT_PX, above)
  return { left, width, top: null, bottom: at.viewHeight - at.lineTop, maxHeight }
}

export function scrollToShow(
  itemTop: number,
  itemHeight: number,
  scrollTop: number,
  viewHeight: number,
): number | null {
  if (itemTop < scrollTop) return itemTop
  const itemBottom = itemTop + itemHeight
  return itemBottom > scrollTop + viewHeight ? itemBottom - viewHeight : null
}

export function registryNames(
  sources: RegistrySources,
  previous: RegistryNames | null,
): RegistryNames {
  const { lamps, groups, rooms, masters, inputs, schedules } = sources
  return {
    lamp: lamps?.map((l) => ({ name: l.name, id: l.virtual_lamp_id })) ?? previous?.lamp ?? [],
    group: groups?.map((g) => ({ name: g.name, id: g.group_id })) ?? previous?.group ?? [],
    room: rooms?.map((r) => ({ name: r.name, id: r.id })) ?? previous?.room ?? [],
    master: masters?.map((m) => ({ name: m.name, id: m.id })) ?? previous?.master ?? [],
    input:
      inputs?.flatMap((d) => (d.name ? [{ name: d.name, id: d.short_address }] : [])) ??
      previous?.input ??
      [],
    schedule:
      schedules?.map((s) => ({ name: s.schedule_id, id: null })) ?? previous?.schedule ?? [],
  }
}
