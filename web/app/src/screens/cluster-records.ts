import type {
  ClusterBirthMark,
  ClusterInfo,
  ClusterNodePart,
  ClusterPart,
  ClusterPartWrite,
  ClusterRecord,
  ClusterRecordItem,
  ClusterRecordKind,
} from '../api/types.js'
import { ADAPTER } from '../format.js'
import { MAX_CLUSTER_NAME_BYTES, type Option, utf8Bytes } from './cluster-view.js'

export type Kind = ClusterRecordKind

export const NUMBERS_PER_NODE = 16
export const RECORD_NUMBER_MAX = 127
export const LEVEL_TOP = 254

const PREFIX: Record<Kind, string> = { channel: 'CH', scene: 'CS' }
const LOCAL_PREFIX: Record<Kind, string> = { channel: 'G', scene: 'S' }
const NOUN: Record<Kind, string> = { channel: 'channel', scene: 'scene' }

export const NEW_LINK = { send: true, accept: false }

export const EMPTY_NAME = 'A name cannot be empty: type one, or Discard to keep the current name.'

export function recordLabel(kind: Kind, number: number): string {
  return `${PREFIX[kind]}${number}`
}

export function localLabel(kind: Kind, local: number, adapter = ADAPTER): string {
  const head = adapter === ADAPTER ? '' : `A${adapter}·`
  return `${head}${LOCAL_PREFIX[kind]}${local}`
}

export function homeOf(number: number): number {
  return Math.floor(number / NUMBERS_PER_NODE)
}

export function localOf(part: ClusterPart): number {
  return part.group ?? part.scene ?? 0
}

export function sameMark(a: ClusterBirthMark, b: ClusterBirthMark): boolean {
  return a.generation === b.generation && a.nonce === b.nonce
}

interface Marked {
  number: number
  birth_mark: ClusterBirthMark
}

export function recordKey(kind: Kind, rec: Marked): string {
  return `${kind}:${rec.number}:${rec.birth_mark.generation}:${rec.birth_mark.nonce}`
}

export function isHome(rec: ClusterRecord): boolean {
  return rec.source === 'own'
}

export const hasLamps = (rec: Pick<ClusterRecord, 'kind'>): boolean => rec.kind !== 'switch'

export interface HomeName {
  editable: boolean
  text: string
  openNode: number | null
}

export function homeName(kind: Kind, rec: ClusterRecord): HomeName {
  const label = recordLabel(kind, rec.number)
  const k = rec.home_node
  if (isHome(rec)) return { editable: true, text: `kept on this node, the home of ${label}`, openNode: null }
  if (rec.source === 'copy')
    return { editable: false, text: `home node ${k} not heard · the name is this node's copy`, openNode: null }
  if (rec.source === 'stale')
    return { editable: false, text: `kept on node ${k} · cannot be renamed or deleted until node ${k} answers`, openNode: k }
  return { editable: true, text: `kept on node ${k}, the home of ${label}: renamed and deleted through this node`, openNode: null }
}

export function homeCell(rec: ClusterRecord): string {
  return isHome(rec) ? 'this node' : `node ${rec.home_node}`
}

export function deleteKey(kind: Kind, rec: Marked): string {
  return `del:${recordKey(kind, rec)}`
}

export function finishKey(kind: Kind, part: ClusterPart): string {
  return `fin:${kind}:${part.adapter}:${localOf(part)}`
}

export interface PartState {
  local: number | null
  auto: boolean
  send: boolean
  accept: boolean
}

export interface NameEdit {
  name: string
  revision: number
}

export interface Layer {
  names: Record<string, NameEdit>
  parts: Record<string, PartState>
  lamps: Record<string, number[]>
}

export interface Draft extends Layer {
  pending: Layer
  notes: Record<string, string>
}

export const EMPTY_LAYER: Layer = { names: {}, parts: {}, lamps: {} }
export const EMPTY_DRAFT: Draft = { ...EMPTY_LAYER, pending: EMPTY_LAYER, notes: {} }

export const AUTO_LOCAL = -1
export const AUTO_PART: PartState = { local: null, auto: true, send: true, accept: true }

export interface Records {
  channel: ClusterRecordItem[]
  scene: ClusterRecordItem[]
}

export interface OwnParts {
  channel: ClusterNodePart[]
  scene: ClusterNodePart[]
}

export function partKey(kind: Kind, rec: Marked, node: number): string {
  return `${recordKey(kind, rec)}@${node}`
}

export function keyNode(key: string): number {
  return Number(key.slice(key.lastIndexOf('@') + 1))
}

export function keyRecord(key: string): string {
  const at = key.lastIndexOf('@')
  return at < 0 ? key : key.slice(0, at)
}

export function keyNumber(key: string): number {
  return Number(key.split(':')[1])
}

export function ownPartOf(rec: Marked, own: ClusterNodePart[]): ClusterNodePart | null {
  return (
    own.find(
      (p) => p.adapter === ADAPTER && p.record.number === rec.number && sameMark(p.record.birth_mark, rec.birth_mark),
    ) ?? null
  )
}

export function nodePartOf(rec: Marked, parts: ClusterNodePart[], node: number): ClusterNodePart | null {
  return ownPartOf(rec, parts.filter((p) => p.node === node))
}

export function serverPart(part: ClusterNodePart | null): PartState {
  return part ? { local: localOf(part), auto: false, send: part.send, accept: part.accept } : { local: null, auto: false, ...NEW_LINK }
}

export function samePart(a: PartState, b: PartState): boolean {
  if (a.local !== b.local || a.auto !== b.auto) return false
  return a.local === null || (a.send === b.send && a.accept === b.accept)
}

export function composition(part: ClusterNodePart | null): number[] {
  if (!part) return []
  return part.lamps.filter((m) => m.mark !== 'leaving').map((m) => m.virtual_lamp_id).sort((a, b) => a - b)
}

export function lampBase(part: ClusterNodePart | null): number[] {
  return composition(part)
}

export function editsInPlace(state: PartState, server: ClusterNodePart | null): boolean {
  if (!server) return false
  return server.taken || (!state.auto && state.local === localOf(server))
}

function sameList(a: number[], b: number[]): boolean {
  return a.length === b.length && a.every((v, i) => v === b[i])
}

function without<T>(map: Record<string, T>, key: string): Record<string, T> {
  if (!(key in map)) return map
  const next = { ...map }
  delete next[key]
  return next
}

function dropPending(draft: Draft, what: keyof Layer, key: string): Draft {
  if (!(key in draft.pending[what]) && !(`${what}:${key}` in draft.notes)) return draft
  const layer: Record<string, unknown> = { ...draft.pending[what] }
  delete layer[key]
  return { ...draft, pending: { ...draft.pending, [what]: layer }, notes: without(draft.notes, `${what}:${key}`) }
}

export function partShown(draft: Draft, key: string, server: ClusterNodePart | null): PartState {
  return draft.parts[key] ?? draft.pending.parts[key] ?? serverPart(server)
}

export function lampsShown(draft: Draft, key: string, server: ClusterNodePart | null): number[] {
  return draft.lamps[key] ?? draft.pending.lamps[key] ?? lampBase(server)
}

export function nameShown(draft: Draft, kind: Kind, rec: ClusterRecord): string {
  const key = recordKey(kind, rec)
  return draft.names[key]?.name ?? draft.pending.names[key]?.name ?? rec.name
}

function keepsLamps(lamps: Record<string, number[]>, key: string, next: PartState, server: ClusterNodePart | null): boolean {
  if (next.auto) return true
  const held = lamps[key]
  return editsInPlace(next, server) && held !== undefined && !sameList(held, lampBase(server))
}

export function editPart(draft: Draft, key: string, server: ClusterNodePart | null, change: Partial<PartState>): Draft {
  const base = serverPart(server)
  const next = { ...partShown(draft, key, server), ...change }
  const d = dropPending(draft, 'parts', key)
  const parts = samePart(next, base) ? without(d.parts, key) : { ...d.parts, [key]: next }
  const lamps = keepsLamps(d.lamps, key, next, server) ? d.lamps : without(d.lamps, key)
  return { ...d, parts, lamps }
}

export function chooseAuto(draft: Draft, key: string, server: ClusterNodePart | null): Draft {
  const d = editPart(draft, key, server, AUTO_PART)
  const prefill = server && !server.taken ? composition(server) : lampsShown(draft, key, null)
  return editLamps(d, key, server, () => prefill)
}

export function editLamps(draft: Draft, key: string, server: ClusterNodePart | null, fn: (ids: number[]) => number[]): Draft {
  const next = [...new Set(fn(lampsShown(draft, key, server)))].sort((a, b) => a - b)
  const d = dropPending(draft, 'lamps', key)
  const auto = (d.parts[key] ?? d.pending.parts[key])?.auto === true
  const keep = auto || !sameList(next, lampBase(server))
  return { ...d, lamps: keep ? { ...d.lamps, [key]: next } : without(d.lamps, key) }
}

function clipTyped(raw: string): string {
  const points = Array.from(raw)
  while (utf8Bytes(points.join('')) > MAX_CLUSTER_NAME_BYTES) points.pop()
  return points.join('')
}

export function editName(draft: Draft, kind: Kind, rec: ClusterRecord, raw: string): Draft {
  const key = recordKey(kind, rec)
  const name = clipTyped(raw)
  const d = dropPending(draft, 'names', key)
  const names = name === rec.name ? without(d.names, key) : { ...d.names, [key]: { name, revision: d.names[key]?.revision ?? rec.revision } }
  return { ...d, names }
}

export function dropRecord(draft: Draft, recKey: string): Draft {
  const keep = (key: string) => keyRecord(key) !== recKey
  const layer = (l: Layer): Layer => ({
    names: Object.fromEntries(Object.entries(l.names).filter(([k]) => keep(k))),
    parts: Object.fromEntries(Object.entries(l.parts).filter(([k]) => keep(k))),
    lamps: Object.fromEntries(Object.entries(l.lamps).filter(([k]) => keep(k))),
  })
  return { ...layer(draft), pending: layer(draft.pending), notes: draft.notes }
}

export function dropPart(draft: Draft, key: string): Draft {
  const strip = (l: Layer): Layer => ({ names: l.names, parts: without(l.parts, key), lamps: without(l.lamps, key) })
  return { ...strip(draft), pending: strip(draft.pending), notes: without(without(draft.notes, `parts:${key}`), `lamps:${key}`) }
}

function recordByKey(records: Records): Map<string, ClusterRecord> {
  const out = new Map<string, ClusterRecord>()
  for (const kind of ['channel', 'scene'] as const) {
    for (const rec of records[kind]) out.set(recordKey(kind, rec), rec)
  }
  return out
}

function kindOfKey(key: string): Kind {
  return key.startsWith('scene:') ? 'scene' : 'channel'
}

export interface ReadView {
  records: Records
  all: OwnParts
  unread: Record<Kind, number[]>
}

function serverOf(key: string, rec: ClusterRecord, view: ReadView): ClusterNodePart | null {
  return nodePartOf(rec, view.all[kindOfKey(key)], keyNode(key))
}

function unreadKey(key: string, view: ReadView): boolean {
  return view.unread[kindOfKey(key)].includes(keyNode(key))
}

function pruneLayer(l: Layer, view: ReadView, sent: (what: keyof Layer, key: string) => boolean): Layer {
  const byKey = recordByKey(view.records)
  const rec = (key: string) => byKey.get(keyRecord(key))
  const names = Object.entries(l.names).filter(([key, e]) => rec(key) !== undefined && rec(key)?.name !== e.name)
  const parts = Object.entries(l.parts).filter(([key, state]) => {
    const r = rec(key)
    if (!r) return false
    if (unreadKey(key, view)) return true
    const server = serverOf(key, r, view)
    if (state.auto) return !(sent('parts', key) && server?.taken)
    return !samePart(state, serverPart(server))
  })
  const lamps = Object.entries(l.lamps).filter(([key, ids]) => {
    const r = rec(key)
    if (!r) return false
    if (unreadKey(key, view)) return true
    const server = serverOf(key, r, view)
    const auto = l.parts[key]?.auto === true
    if (sent('lamps', key)) return !(server && (server.taken || !auto) && sameList(ids, composition(server)))
    if (auto) return true
    return server !== null && !sameList(ids, lampBase(server))
  })
  return { names: Object.fromEntries(names), parts: Object.fromEntries(parts), lamps: Object.fromEntries(lamps) }
}

function keptNotes(notes: Record<string, string>, edits: Layer, pending: Layer): Record<string, string> {
  return Object.fromEntries(
    Object.entries(notes).filter(([k]) => {
      const at = k.indexOf(':')
      const what = k.slice(0, at) as keyof Layer
      const key = k.slice(at + 1)
      return key in edits[what] || key in pending[what]
    }),
  )
}

export function draftOnRead(draft: Draft, view: ReadView, readOnly = false): Draft {
  if (readOnly) return EMPTY_DRAFT
  const edits = pruneLayer(draft, view, (what, key) => `${what}:${key}` in draft.notes)
  const pending = pruneLayer(draft.pending, view, () => true)
  const next: Draft = { ...edits, pending, notes: keptNotes(draft.notes, edits, pending) }
  return sameDraft(next, draft) ? draft : next
}

function sameDraft(a: Draft, b: Draft): boolean {
  const count = (d: Draft) =>
    [d.names, d.parts, d.lamps, d.pending.names, d.pending.parts, d.pending.lamps, d.notes].map((m) => Object.keys(m).length).join()
  return count(a) === count(b)
}

export interface DraftItem {
  key: string
  kind: Kind
  number: number
  node: number
  what: 'name' | 'part' | 'lamps'
  label: string
}

function itemOf(key: string, what: DraftItem['what']): DraftItem {
  const kind = kindOfKey(key)
  const number = keyNumber(key)
  const node = what === 'name' ? homeOf(number) : keyNode(key)
  const where = what === 'name' ? '' : ` on node ${node}`
  return { key, kind, number, node, what, label: `${recordLabel(kind, number)} ${what}${where}` }
}

const KIND_ORDER: Record<Kind, number> = { channel: 0, scene: 1 }
const WHAT_ORDER: Record<DraftItem['what'], number> = { name: 0, part: 1, lamps: 2 }

export function draftItems(draft: Draft): DraftItem[] {
  const items = [
    ...Object.keys(draft.names).map((key) => itemOf(key, 'name')),
    ...Object.keys(draft.parts).map((key) => itemOf(key, 'part')),
    ...Object.keys(draft.lamps)
      .filter((key) => !(key in draft.parts))
      .map((key) => itemOf(key, 'lamps')),
  ]
  return items.sort(
    (a, b) =>
      KIND_ORDER[a.kind] - KIND_ORDER[b.kind] || a.number - b.number || WHAT_ORDER[a.what] - WHAT_ORDER[b.what] || a.node - b.node,
  )
}

export function draftLine(items: DraftItem[]): string {
  if (items.length === 0) return 'No unsaved changes'
  const noun = items.length === 1 ? 'unsaved change' : 'unsaved changes'
  const nodes = new Set(items.map((i) => i.node)).size
  return `${items.length} ${noun} on ${nodes} ${nodes === 1 ? 'node' : 'nodes'} · ${items.map((i) => i.label).join(', ')}`
}

export function editsOf(draft: Draft, key: string): number {
  return draftItems(draft).filter((i) => keyRecord(i.key) === key).length
}

const STRAY_TAIL: Record<ClusterNodePart['link'], string> = { live: '', orphan: ' · left over', unknown: ' · not heard' }

function stillHolds(kind: Kind, part: ClusterNodePart, draft: Draft, node: number): boolean {
  if (part.link !== 'live') return true
  const moved = draft.parts[partKey(kind, part.record, node)]
  return moved === undefined || moved.local === localOf(part)
}

export interface Holder {
  label: string
  drafted: boolean
}

export function holderOf(
  kind: Kind,
  local: number,
  parts: ClusterNodePart[],
  draft: Draft,
  exceptKey: string,
  node: number,
): Holder | null {
  const mine = parts.filter((p) => p.node === node && p.adapter === ADAPTER)
  const server = mine.find((p) => localOf(p) === local && stillHolds(kind, p, draft, node))
  if (server) {
    if (partKey(kind, server.record, node) === exceptKey) return null
    const label = recordLabel(kind, server.record.number)
    return { label: `${label}${STRAY_TAIL[server.link]}`, drafted: false }
  }
  for (const [key, state] of Object.entries(draft.parts)) {
    if (key !== exceptKey && kindOfKey(key) === kind && keyNode(key) === node && state.local === local) {
      return { label: recordLabel(kind, keyNumber(key)), drafted: true }
    }
  }
  return null
}

export function takenText(kind: Kind, local: number, holder: Holder): string {
  const what = localLabel(kind, local)
  if (holder.drafted) return `${what} is also chosen for ${holder.label} in this draft. A group is the part of one record only.`
  return `${what} is the part of ${holder.label}. Remove it there first; the draft does not move it.`
}

function holderTail(holder: Holder): string {
  return holder.drafted ? ` · chosen for ${holder.label}` : ` · part of ${holder.label}`
}

export interface LocalInfo {
  id: number
  name: string
  members: number | null
}

const NOT_IN_LABEL: Record<Kind, string> = { channel: 'Not in this channel', scene: 'Not in this scene' }

export interface OptionsFor {
  kind: Kind
  locals: LocalInfo[]
  parts: ClusterNodePart[]
  draft: Draft
  key: string
  node: number
  hasPart: boolean
}

export function localOptions(o: OptionsFor): Option[] {
  const options: Option[] = o.hasPart ? [] : [{ value: null, label: NOT_IN_LABEL[o.kind] }]
  if (o.kind === 'channel') options.push({ value: AUTO_LOCAL, label: 'Automatic · a free group' })
  for (const l of o.locals) {
    const holder = holderOf(o.kind, l.id, o.parts, o.draft, o.key, o.node)
    const name = l.name ? ` · ${l.name}` : ''
    const count = l.members === null ? '' : ` · ${l.members} lamp${l.members === 1 ? '' : 's'}`
    options.push({ value: l.id, label: `${localLabel(o.kind, l.id)}${name}${holder ? holderTail(holder) : count}` })
  }
  return options
}

export interface NodeInPart {
  node: number
  silent: boolean
}

export function nodesTakingPart(number: number, parts: ClusterNodePart[]): NodeInPart[] {
  const seen = new Map<number, NodeInPart>()
  for (const p of parts) {
    if (p.record.number !== number || p.link !== 'live' || seen.has(p.node)) continue
    seen.set(p.node, { node: p.node, silent: p.source === 'stale' })
  }
  return [...seen.values()].sort((a, b) => a.node - b.node)
}

export function ignoringNodes(number: number, parts: ClusterNodePart[], ownNode: number): number[] {
  const nodes = parts
    .filter((p) => p.record.number === number && p.link === 'live' && !p.accept && p.node !== ownNode)
    .map((p) => p.node)
  return [...new Set(nodes)].sort((a, b) => a - b)
}

export function recallsOn(kind: Kind, number: number, parts: ClusterNodePart[]): string {
  const live = parts.filter((p) => p.record.number === number && p.link === 'live')
  live.sort((a, b) => a.node - b.node || a.adapter - b.adapter)
  return live.map((p) => `N${p.node} ${localLabel(kind, localOf(p), p.adapter)}`).join(' · ')
}

export function unreadText(nodes: number[], others = false): string {
  const noun = nodes.length === 1 ? 'node' : 'nodes'
  const named = nodes.length > 0 ? [`${noun} ${nodes.join(', ')} not read`] : []
  return [...named, ...(others ? ['other nodes not read'] : [])].join(' · ')
}

export function partNodes(info: ClusterInfo | null, kind: Kind, ownNode: number): number[] {
  const nodes = new Set([ownNode])
  for (const row of info?.nodes ?? []) {
    if ((kind === 'channel' ? row.channel_parts : row.scene_parts) > 0) nodes.add(row.node)
  }
  return [...nodes].sort((a, b) => a - b)
}

export function orphansOf(own: ClusterNodePart[], records: Marked[] = []): ClusterNodePart[] {
  const listed = (p: ClusterNodePart) =>
    records.some((r) => r.number === p.record.number && sameMark(r.birth_mark, p.record.birth_mark))
  return own
    .filter((p) => p.link === 'orphan' || (p.link === 'unknown' && !listed(p)))
    .sort((a, b) => a.record.number - b.record.number)
}

export function orphanName(kind: Kind, part: ClusterNodePart, records: ClusterRecord[]): string {
  if (part.link === 'unknown') return `${NOUN[kind]} not heard yet`
  const again = records.some((r) => r.number === part.record.number)
  return again ? `an earlier ${recordLabel(kind, part.record.number)}` : `deleted ${NOUN[kind]}`
}

export interface StrayFace {
  chip: string
  act: string
}

export function strayFace(part: ClusterNodePart): StrayFace {
  if (part.link === 'unknown') return { chip: `home node ${homeOf(part.record.number)} not heard`, act: 'Unlink' }
  return { chip: 'left over', act: 'Finish delete' }
}

export type NumberRead = { ok: true; number: number | null; home: number } | { ok: false; text: string; node: number | null }

export function parseRecordNumber(kind: Kind, raw: string, ownNode: number, silent: (node: number) => boolean = () => false): NumberRead {
  const text = raw.trim().replace(/^(CH|CS)/i, '')
  if (text === '') return { ok: true, number: null, home: ownNode }
  const n = /^\d+$/.test(text) ? Number(text) : NaN
  if (!Number.isInteger(n) || n > RECORD_NUMBER_MAX) return { ok: false, text: 'A number is 0–127.', node: null }
  const home = homeOf(n)
  if (home !== ownNode && silent(home)) {
    const label = recordLabel(kind, n)
    return { ok: false, text: `${label} is in the block of node ${home}, which is silent: it can be created when node ${home} answers again.`, node: home }
  }
  return { ok: true, number: n, home }
}

export function elsewhereText(kind: Kind, number: number, ownNode: number): string | null {
  const home = homeOf(number)
  return home === ownNode ? null : `${recordLabel(kind, number)} is in the block of node ${home}: it is created there, through this node`
}

export function blockText(kind: Kind, ownNode: number): string {
  const first = ownNode * NUMBERS_PER_NODE
  return `this node's numbers: ${recordLabel(kind, first)}–${recordLabel(kind, first + NUMBERS_PER_NODE - 1)}`
}

export type Preset = 'own' | 'same'

export interface PlanRow {
  local: number
  label: string
  action: 'create' | 'link' | 'skip'
  number: number
  name: string
  text: string
}

function planRow(kind: Kind, preset: Preset, l: LocalInfo, records: ClusterRecord[], own: ClusterNodePart[], ownNode: number): PlanRow {
  const number = preset === 'own' ? ownNode * NUMBERS_PER_NODE + l.id : l.id
  const base = { local: l.id, label: `${localLabel(kind, l.id)}${l.name ? ` · ${l.name}` : ''}`, number, name: l.name }
  const rec = records.find((r) => r.number === number)
  const target = recordLabel(kind, number)
  const local = localLabel(kind, l.id)
  const holder = own.find((p) => p.adapter === ADAPTER && localOf(p) === l.id)
  if (holder) {
    const tail = STRAY_TAIL[holder.link]
    return { ...base, action: 'skip', text: `skipped: ${local} is the part of ${recordLabel(kind, holder.record.number)}${tail}` }
  }
  if (rec && !hasLamps(rec)) return { ...base, action: 'skip', text: `skipped: ${target} is a switch without lamps` }
  if (rec) {
    const has = ownPartOf(rec, own)
    if (has) return { ...base, action: 'skip', text: `skipped: ${target} already has ${localLabel(kind, localOf(has))} of this node` }
    return { ...base, action: 'link', text: `${target} exists: link ${local} to it` }
  }
  if (homeOf(number) === ownNode) {
    const named = l.name ? ` “${l.name}”` : ''
    return { ...base, action: 'create', text: `create ${target}${named} and link ${local}` }
  }
  const node = homeOf(number)
  return { ...base, action: 'skip', text: `${target} does not exist; only node ${node} creates ${NOUN[kind]}s ${node * NUMBERS_PER_NODE}–${node * NUMBERS_PER_NODE + NUMBERS_PER_NODE - 1}` }
}

export function presetPlan(
  kind: Kind,
  preset: Preset,
  locals: LocalInfo[],
  records: ClusterRecord[],
  own: ClusterNodePart[],
  ownNode: number,
): PlanRow[] {
  return locals.map((l) => planRow(kind, preset, l, records, own, ownNode))
}

export function offeredLocals(locals: LocalInfo[]): LocalInfo[] {
  return locals.filter((l) => l.name !== '' || (l.members ?? 0) > 0)
}

export interface PresetPorts {
  create: (kind: Kind, number: number, name: string) => Promise<ClusterRecord>
  link: (kind: Kind, local: number, body: ClusterPartWrite) => Promise<unknown>
  refusal: (e: unknown) => string
}

export interface PresetOutcome {
  local: number
  state: 'done' | 'skipped' | 'refused'
  text: string
}

export async function retryNonce<T>(create: () => Promise<T>): Promise<T> {
  try {
    return await create()
  } catch (e) {
    if (!isNonceTaken(e)) throw e
    return create()
  }
}

function createOnce(kind: Kind, row: PlanRow, ports: PresetPorts): Promise<ClusterRecord> {
  return retryNonce(() => ports.create(kind, row.number, row.name))
}

export function isConflict(e: unknown, cause: string): boolean {
  return e instanceof Error && 'code' in e && (e as { code: unknown }).code === 'conflict' && e.message === cause
}

export function isNonceTaken(e: unknown): boolean {
  return isConflict(e, 'cluster_nonce_taken')
}

async function runRow(kind: Kind, row: PlanRow, records: ClusterRecord[], ports: PresetPorts): Promise<PresetOutcome> {
  if (row.action === 'skip') return { local: row.local, state: 'skipped', text: row.text }
  const rec = row.action === 'create' ? await createOnce(kind, row, ports) : records.find((r) => r.number === row.number)
  if (!rec) return { local: row.local, state: 'refused', text: `${recordLabel(kind, row.number)} is gone` }
  const record = { number: rec.number, birth_mark: rec.birth_mark }
  await ports.link(kind, row.local, { record, ...NEW_LINK })
  const made = row.action === 'create' ? `created ${recordLabel(kind, rec.number)} · ` : ''
  return { local: row.local, state: 'done', text: `${made}${localLabel(kind, row.local)} linked to ${recordLabel(kind, rec.number)}` }
}

export async function runPreset(
  kind: Kind,
  rows: PlanRow[],
  records: ClusterRecord[],
  ports: PresetPorts,
): Promise<PresetOutcome[]> {
  const out: PresetOutcome[] = []
  for (const row of rows) {
    try {
      out.push(await runRow(kind, row, records, ports))
    } catch (e) {
      out.push({ local: row.local, state: 'refused', text: ports.refusal(e) })
    }
  }
  return out
}

export function levelBody(level: number): { power: 'on' | 'off'; level?: number } {
  return level === 0 ? { power: 'off' } : { power: 'on', level: Math.min(LEVEL_TOP, level) }
}

const REACHES: Record<Kind, string> = {
  channel: 'On, Off and the level given on this page still reach',
  scene: 'Recall given on this page still reaches',
}

export function partNote(kind: Kind, number: number, state: PartState, linked: boolean, own = true): string | null {
  if (state.local === null) return null
  const label = recordLabel(kind, number)
  const local = localLabel(kind, state.local)
  const accept = state.accept || !own
    ? ''
    : `Accept is off: this node will ignore commands for ${label} from other nodes. ${REACHES[kind]} ${local}. `
  const kept =
    kind === 'channel' && linked
      ? `${local} is linked as it is: it keeps its name, and its lamps are edited here, written into ${local} itself. Automatic instead unlinks ${local}, which stays an ordinary group with its lamps, and takes a free group for the channel.`
      : ''
  const text = `${accept}${kept}`.trim()
  return text === '' ? null : text
}

export function ignoreNote(kind: Kind, number: number, node: number): string {
  const tail = kind === 'channel' ? 'so nothing sent from here changes its lamps' : 'so a Recall from here does not reach it'
  return `Node ${node} has Accept off: it will ignore commands for ${recordLabel(kind, number)}, ${tail}.`
}

export function presetUnit(kind: Kind, preset: Preset, ownNode: number): string {
  const local = kind === 'channel' ? 'group N' : 'scene N'
  const target = kind === 'channel' ? 'channel' : 'cluster scene'
  if (preset === 'own') return `${local} becomes ${target} 16·node + N of this node, created here`
  if (ownNode === 0) return `${local} goes to ${target} N; the missing ones are created here`
  return `${local} goes to ${target} N; on node ${ownNode} only existing ${NOUN[kind]}s are linked`
}

export function ignoresChip(nodes: number[]): string | null {
  if (nodes.length === 0) return null
  if (nodes.length === 1) return `node ${nodes[0]} ignores`
  return `nodes ${nodes.join(', ')} ignore`
}
