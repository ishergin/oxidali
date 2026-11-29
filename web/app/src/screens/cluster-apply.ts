import type {
  ClusterLampsChannel,
  ClusterNodePart,
  ClusterPartWrite,
  ClusterRecord,
  GroupApplyOutcome,
  Operation,
} from '../api/types.js'
import {
  type Draft,
  EMPTY_NAME,
  type Kind,
  type Layer,
  type OwnParts,
  type PartState,
  type Records,
  holderOf,
  homeOf,
  editsInPlace,
  isConflict,
  keyNode,
  keyNumber,
  keyRecord,
  lampBase,
  localLabel,
  localOf,
  nodePartOf,
  recordKey,
  recordLabel,
  samePart,
  serverPart,
  takenText,
} from './cluster-records.js'
import { clipName, lampsFailureText, notAppliedText, refusalOf, unknownText, unreachableText } from './cluster-view.js'

export const OWN_BATCH_MAX = 64
export const RELAY_BATCH_MAX = 2
export const BUSY_RETRIES = 3
export const BUSY_RETRY_MS = 2000

export type What = 'name' | 'part' | 'lamps' | 'step'

interface Base {
  key: string
  item: string
  node: number
  what: What
}

export interface LampEntry {
  key: string
  item: string
  channel: ClusterLampsChannel
  adds: boolean
  removes: boolean
  restore: { local: number; body: ClusterPartWrite } | null
}

export type Step =
  | (Base & { op: 'refuse'; text: string; keeps?: { kind: Kind; local: number } })
  | (Base & { op: 'rename'; kind: Kind; number: number; name: string; revision: number })
  | (Base & { op: 'unlink'; kind: Kind; local: number })
  | (Base & { op: 'link'; kind: Kind; local: number; body: ClusterPartWrite })
  | (Base & { op: 'flags'; kind: Kind; local: number; body: ClusterPartWrite })
  | { op: 'lamps'; node: number; entries: LampEntry[] }

export interface Plan {
  steps: Step[]
  me: number
}

interface PlanCtx {
  draft: Draft
  records: Map<string, ClusterRecord>
  all: OwnParts
  me: number
}

function kindOf(key: string): Kind {
  return key.startsWith('scene:') ? 'scene' : 'channel'
}

function nameSteps(c: PlanCtx): Step[] {
  const out: Step[] = []
  for (const [key, edit] of Object.entries(c.draft.names)) {
    const rec = c.records.get(key)
    if (!rec) continue
    const kind = kindOf(key)
    const base = { key, item: `${recordLabel(kind, rec.number)} name`, node: homeOf(rec.number), what: 'name' as const }
    const name = clipName(edit.name)
    if (name === rec.name) continue
    if (name === '') out.push({ ...base, op: 'refuse', text: EMPTY_NAME })
    else out.push({ ...base, op: 'rename', kind, number: rec.number, name, revision: edit.revision })
  }
  return out
}

function recordOf(rec: ClusterRecord) {
  return { number: rec.number, birth_mark: rec.birth_mark }
}

function freedByAuto(c: PlanCtx, key: string, node: number, local: number): string | null {
  for (const [other, state] of Object.entries(c.draft.parts)) {
    if (other === key || !state.auto || keyNode(other) !== node || kindOf(other) !== 'channel') continue
    const rec = c.records.get(keyRecord(other))
    const server = rec ? nodePartOf(rec, c.all.channel, node) : null
    if (rec && server && !server.taken && localOf(server) === local) return recordLabel('channel', rec.number)
  }
  return null
}

function partSteps(c: PlanCtx, key: string, state: PartState): Step[] {
  const rec = c.records.get(keyRecord(key))
  if (!rec || state.auto) return []
  const kind = kindOf(key)
  const node = keyNode(key)
  const base = { key, item: `${recordLabel(kind, rec.number)} part on node ${node}`, node, what: 'part' as const }
  const server = nodePartOf(rec, c.all[kind], node)
  const was = server ? localOf(server) : null
  const body = { record: recordOf(rec), send: state.send, accept: state.accept }
  if (server?.taken) return samePart(state, serverPart(server)) ? [] : [{ ...base, op: 'flags', kind, local: was ?? 0, body }]
  const holder = state.local === null ? null : holderOf(kind, state.local, c.all[kind], c.draft, key, node)
  if (state.local !== null && holder) {
    const keeps = was === null ? undefined : { kind, local: was }
    return [{ ...base, op: 'refuse', text: takenText(kind, state.local, holder), keeps }]
  }
  const leaving = kind === 'channel' && state.local !== null ? freedByAuto(c, key, node, state.local) : null
  if (state.local !== null && leaving) {
    const text = `${localLabel(kind, state.local)} leaves ${leaving} in this Apply and is linked again if ${leaving} takes no group; link it after this Apply.`
    return [{ ...base, op: 'refuse', text, keeps: was === null ? undefined : { kind, local: was } }]
  }
  const steps: Step[] = []
  if (was !== null && state.local !== was) steps.push({ ...base, op: 'unlink', kind, local: was })
  if (state.local !== null && !samePart(state, serverPart(server))) steps.push({ ...base, op: 'link', kind, local: state.local, body })
  return steps
}

function emptyText(server: ClusterNodePart | null, inPlace: boolean): string {
  if (server?.taken) return 'The last lamp leaves the channel with Remove, which frees the group.'
  if (inPlace && server) return `A linked group keeps at least one lamp: Remove unlinks G${server.group} and leaves its lamps in it.`
  return 'A new part needs at least one lamp: add lamps, or choose a group.'
}

function entryBase(server: ClusterNodePart | null, auto: boolean): number[] {
  return auto && !server?.taken ? [] : lampBase(server)
}

function lampEntry(c: PlanCtx, key: string, ids: number[]): { entry: LampEntry | null; steps: Step[] } {
  const rec = c.records.get(keyRecord(key))
  if (!rec || kindOf(key) !== 'channel') return { entry: null, steps: [] }
  const node = keyNode(key)
  const item = `${recordLabel('channel', rec.number)} lamps on node ${node}`
  const server = nodePartOf(rec, c.all.channel, node)
  const auto = c.draft.parts[key]?.auto === true
  const base = { key, item, node, what: 'lamps' as const }
  const inPlace = editsInPlace(c.draft.parts[key] ?? serverPart(server), server)
  if (!inPlace && !auto) return { entry: null, steps: [] }
  if (ids.length === 0) return { entry: null, steps: [{ ...base, op: 'refuse', text: emptyText(server, inPlace) }] }
  const before = entryBase(server, auto)
  const linked = server && !server.taken && auto ? server : null
  const steps: Step[] = linked
    ? [{ key, item: `${recordLabel('channel', rec.number)} part on node ${node}`, node, what: 'step', op: 'unlink', kind: 'channel', local: localOf(linked) }]
    : []
  const restore = linked ? { local: localOf(linked), body: { record: recordOf(rec), send: linked.send, accept: linked.accept } } : null
  const channel = { number: rec.number, birth_mark: rec.birth_mark, virtual_lamps: ids }
  const adds = ids.some((id) => !before.includes(id))
  const removes = before.some((id) => !ids.includes(id))
  return { entry: { key, item, channel, adds, removes, restore }, steps }
}

function chunk<T>(items: T[], size: number): T[][] {
  const out: T[][] = []
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size))
  return out
}

interface Moves {
  added: number[]
  removed: number[]
}

function movesOf(entry: LampEntry, c: PlanCtx): Moves {
  const rec = c.records.get(keyRecord(entry.key))
  const auto = c.draft.parts[entry.key]?.auto === true
  const before = rec ? entryBase(nodePartOf(rec, c.all.channel, keyNode(entry.key)), auto) : []
  const ids = entry.channel.virtual_lamps
  return { added: ids.filter((id) => !before.includes(id)), removed: before.filter((id) => !ids.includes(id)) }
}

function addersFirst(entries: LampEntry[], c: PlanCtx): LampEntry[] {
  const moves = new Map(entries.map((e) => [e, movesOf(e, c)]))
  const left = [...entries]
  const out: LampEntry[] = []
  while (left.length > 0) {
    const waits = (e: LampEntry) => left.some((o) => o !== e && moves.get(o)!.added.some((id) => moves.get(e)!.removed.includes(id)))
    const at = Math.max(0, left.findIndex((e) => !waits(e)))
    out.push(...left.splice(at, 1))
  }
  return out
}

function lampSteps(c: PlanCtx): Step[] {
  const steps: Step[] = []
  const byNode = new Map<number, LampEntry[]>()
  const keys = new Set([...Object.keys(c.draft.lamps), ...Object.entries(c.draft.parts).filter(([, s]) => s.auto).map(([k]) => k)])
  for (const key of keys) {
    const { entry, steps: pre } = lampEntry(c, key, c.draft.lamps[key] ?? [])
    steps.push(...pre)
    if (entry) byNode.set(keyNode(key), [...(byNode.get(keyNode(key)) ?? []), entry])
  }
  for (const [node, entries] of byNode) {
    entries.sort((a, b) => Number(b.adds) - Number(a.adds) || a.channel.number - b.channel.number)
    const size = node === c.me ? OWN_BATCH_MAX : RELAY_BATCH_MAX
    for (const part of chunk(addersFirst(entries, c), size)) steps.push({ op: 'lamps', node, entries: part })
  }
  return steps
}

const STEP_ORDER: Record<Step['op'], number> = { refuse: 0, rename: 1, unlink: 2, link: 3, lamps: 4, flags: 5 }

function nodeRank(node: number, me: number): number {
  return node === me ? -1 : node
}

export function planApply(draft: Draft, records: Records, all: OwnParts, me: number): Plan {
  const byKey = new Map<string, ClusterRecord>()
  for (const kind of ['channel', 'scene'] as const) for (const rec of records[kind]) byKey.set(recordKey(kind, rec), rec)
  const c: PlanCtx = { draft, records: byKey, all, me }
  const steps = [
    ...nameSteps(c),
    ...Object.entries(draft.parts).flatMap(([key, state]) => partSteps(c, key, state)),
    ...lampSteps(c),
  ]
  const ordered = steps
    .map((s, i) => ({ s, i }))
    .sort((a, b) => nodeRank(a.s.node, me) - nodeRank(b.s.node, me) || STEP_ORDER[a.s.op] - STEP_ORDER[b.s.op] || a.i - b.i)
    .map(({ s }) => s)
  return { steps: ordered, me }
}

export type Verdict =
  | 'done'
  | 'waiting'
  | 'partial'
  | 'failed'
  | 'refused'
  | 'unreachable'
  | 'unknown'
  | 'not_applied'
  | 'not_sent'
  | 'held'
  | 'restored'

export type Remedy = { kind: 'groups'; node: number } | { kind: 'free'; node: number }

export interface Outcome {
  key: string
  item: string
  node: number
  what: What
  verdict: Verdict
  text: string
  word: string | null
  stale: boolean
  remedy: Remedy | null
}

export const LANDED: ReadonlySet<Verdict> = new Set(['done', 'waiting', 'partial', 'restored'])

export interface Accepted {
  operation_id: string
  type: string
}

export interface ApplyPorts {
  rename: (kind: Kind, number: number, name: string, revision: number) => Promise<unknown>
  unlink: (kind: Kind, node: number, local: number) => Promise<unknown>
  link: (kind: Kind, node: number, local: number, body: ClusterPartWrite) => Promise<unknown>
  lamps: (node: number, channels: ClusterLampsChannel[]) => Promise<unknown>
  follow: (accepted: Accepted, onUpdate: (op: Operation) => void) => Promise<Operation>
  refusal: (e: unknown) => string
  sleep: (ms: number) => Promise<void>
  progress: (key: string, text: string) => void
}

interface Settled {
  verdict: Verdict
  text: string
  word: string | null
  message: string | null
  op: Operation | null
}

function acceptedOf(answer: unknown): Accepted | null {
  const a = answer as Partial<Accepted> | null
  return a && typeof a.operation_id === 'string' && typeof a.type === 'string' ? { operation_id: a.operation_id, type: a.type } : null
}

const TERMINAL_OK = 'succeeded'
const UNCOMMITTED = 'cluster_lamps_uncommitted'
const OWN_UNKNOWN = 'The node did not report the end of the write yet; the next read shows what landed.'

function relayVerdict(node: number, op: Operation): Settled {
  const r = op.result ?? {}
  const base = { op, message: r.message ?? null }
  switch (r.outcome) {
    case 'applied':
      return { ...base, verdict: 'done', text: `Applied on node ${node}.`, word: null }
    case 'refused': {
      const said = refusalOf(r.status, r.error ?? '', r.message ?? '', 'records').text
      const word = [r.status, r.error].filter((v) => v !== undefined).join(' ') + (r.message ? ` · ${r.message}` : '')
      return { ...base, verdict: 'refused', text: `Node ${node} refused: ${said}`, word }
    }
    case 'unreachable':
      return { ...base, verdict: 'unreachable', text: unreachableText(node, r.cause), word: null }
    case 'not_applied':
      return { ...base, verdict: 'not_applied', text: notAppliedText(node), word: null }
    default:
      return { ...base, verdict: 'unknown', text: unknownText(node), word: null }
  }
}

function ownVerdict(op: Operation): Settled {
  if (op.status === TERMINAL_OK) return { verdict: 'done', text: 'done', word: null, message: null, op }
  if (op.status === 'failed' || op.status === 'cancelled') {
    const message = op.error?.message ?? null
    if (message === UNCOMMITTED) return { verdict: 'unknown', text: lampsFailureText(message), word: message, message, op }
    return { verdict: 'failed', text: lampsFailureText(message ?? undefined), word: message, message, op }
  }
  return { verdict: 'unknown', text: OWN_UNKNOWN, word: null, message: null, op }
}

function thrown(e: unknown, node: number, ports: ApplyPorts): Settled {
  if (isConflict(e, 'cluster_node_silent'))
    return { verdict: 'not_sent', text: `Node ${node} is silent, so nothing was sent. Its part stays as it was.`, word: 'cluster_node_silent', message: 'cluster_node_silent', op: null }
  const message = e instanceof Error ? e.message : null
  return { verdict: 'refused', text: ports.refusal(e), word: null, message, op: null }
}

async function settle(send: () => Promise<unknown>, node: number, keys: string[], ports: ApplyPorts): Promise<Settled> {
  let answer: unknown
  try {
    answer = await send()
  } catch (e) {
    return thrown(e, node, ports)
  }
  const accepted = acceptedOf(answer)
  if (!accepted) return { verdict: 'done', text: 'done', word: null, message: null, op: null }
  const relay = accepted.type === 'cluster_relay'
  const onUpdate = (op: Operation) => keys.forEach((k) => ports.progress(k, progressText(op, node, relay)))
  keys.forEach((k) => ports.progress(k, relay ? `Sent to node ${node}; waiting for its answer` : 'Accepted; in progress'))
  try {
    const op = await ports.follow(accepted, onUpdate)
    return relay ? relayVerdict(node, op) : ownVerdict(op)
  } catch {
    return { verdict: 'unknown', text: relay ? unknownText(node) : OWN_UNKNOWN, word: null, message: null, op: null }
  }
}

function progressText(op: Operation, node: number, relay: boolean): string {
  if (relay) return op.result?.outcome === 'unknown' ? unknownText(node) : `Sent to node ${node}; waiting for its answer`
  const r = op.result
  if (r?.parts?.some((p) => p.stage === 'checking')) return 'Looking for a free group on the bus'
  const written = r?.programmed_total ?? r?.programmed?.length ?? 0
  return `Writing to the gear: ${written} lamp${written === 1 ? '' : 's'} written`
}

const REMEDY_OF: Record<string, Remedy['kind']> = { cluster_group_edits_pending: 'groups', cluster_no_free_group: 'free' }

function remedyOf(message: string | null, node: number): Remedy | null {
  const kind = message ? REMEDY_OF[message] : undefined
  return kind ? { kind, node } : null
}

function outcome(base: Base, s: Settled, text?: string): Outcome {
  return {
    ...base,
    verdict: s.verdict,
    text: text ?? s.text,
    word: s.word,
    stale: s.message === 'cluster_stale_revision',
    remedy: remedyOf(s.message, base.node),
  }
}

function held(base: Base, text: string): Outcome {
  return { ...base, verdict: 'held', text, word: null, stale: false, remedy: null }
}

function stepText(step: Step): string {
  switch (step.op) {
    case 'rename':
      return `Renamed to “${step.name}”.`
    case 'unlink':
      return `${localLabel(step.kind, step.local)} unlinked.`
    case 'link':
    case 'flags':
      return `${localLabel(step.kind, step.local)} linked, Send ${step.body.send ? 'on' : 'off'}, Accept ${step.body.accept ? 'on' : 'off'}.`
    default:
      return ''
  }
}

export type Names = (node: number, id: number) => string

function cellLine(c: GroupApplyOutcome, names: (id: number) => string): string {
  return `${names(c.virtual_lamp_id)}${c.reason ? ` failed: ${c.reason}` : ''}`
}

export function lampsReport(entry: LampEntry, op: Operation | null, names: (id: number) => string): { verdict: Verdict; text: string } {
  const r = op?.result
  const group = r?.parts?.find((p) => p.channel === entry.channel.number)?.group ?? null
  const mine = (cells: unknown[] | undefined) =>
    ((cells ?? []) as GroupApplyOutcome[]).filter((c) => group === null || c.group_id === group)
  const written = mine(r?.programmed).length
  const waiting = mine(r?.waiting)
  const failed = mine(r?.failed)
  const total = written + waiting.length + failed.length
  const where = group === null ? '' : ` in ${localLabel('channel', group)}`
  const head = total === 0 ? `Composition saved${where}; nothing to write on the gear.` : `${written} of ${total} lamps written${where}.`
  const wait = waiting.length ? ` ${waiting.map((c) => names(c.virtual_lamp_id)).join(', ')} waiting: the gear has not confirmed ${waiting.length === 1 ? 'it' : 'them'} yet.` : ''
  const fail = failed.length ? ` ${failed.map((c) => cellLine(c, names)).join('; ')}.` : ''
  const verdict: Verdict = failed.length ? 'partial' : waiting.length ? 'waiting' : 'done'
  return { verdict, text: `${head}${wait}${fail}` }
}

interface RunState {
  stuck: Set<string>
  lampsDown: Set<number>
  out: Outcome[]
}

function stuckKey(kind: Kind, node: number, local: number): string {
  return `${kind}:${node}:${local}`
}

function heldBack(step: Step, st: RunState, links: Map<string, number>): string | null {
  if (step.op === 'unlink') {
    const next = links.get(step.key)
    if (next === undefined || !st.stuck.has(stuckKey(step.kind, step.node, next))) return null
    return `${localLabel(step.kind, step.local)} was kept: ${localLabel(step.kind, next)} is still the part of another record.`
  }
  if (step.op !== 'link') return null
  const label = localLabel(step.kind, step.local)
  if (st.stuck.has(stuckKey(step.kind, step.node, step.local))) return `${label} was not linked: it is still the part of another record.`
  if (st.stuck.has(step.key)) return `${label} was not linked: the record's old part could not be removed.`
  return null
}

function sendStep(step: Exclude<Step, { op: 'lamps' | 'refuse' }>, ports: ApplyPorts): Promise<unknown> {
  switch (step.op) {
    case 'rename':
      return ports.rename(step.kind, step.number, step.name, step.revision)
    case 'unlink':
      return ports.unlink(step.kind, step.node, step.local)
    case 'link':
    case 'flags':
      return ports.link(step.kind, step.node, step.local, step.body)
  }
}

async function runSingle(step: Exclude<Step, { op: 'lamps' }>, ports: ApplyPorts, st: RunState, links: Map<string, number>) {
  const base: Base = { key: step.key, item: step.item, node: step.node, what: step.what }
  if (step.op === 'refuse') {
    if (step.keeps) st.stuck.add(stuckKey(step.keeps.kind, step.node, step.keeps.local))
    st.out.push({ ...held(base, step.text), verdict: 'refused' })
    return
  }
  const hold = heldBack(step, st, links)
  if (hold !== null) {
    if (step.op === 'unlink') st.stuck.add(step.key).add(stuckKey(step.kind, step.node, step.local))
    st.out.push(held(base, hold))
    return
  }
  const s = await settle(() => sendStep(step, ports), step.node, [step.key], ports)
  if (step.op === 'unlink' && !LANDED.has(s.verdict)) st.stuck.add(step.key).add(stuckKey(step.kind, step.node, step.local))
  st.out.push(outcome(base, s, s.verdict === 'done' ? stepText(step) : undefined))
}

function lampsHold(e: LampEntry, node: number, st: RunState): string | null {
  if (e.restore && st.stuck.has(e.key)) return 'Not sent: the old group is not known to be unlinked, so the node would refuse a new group for this channel.'
  if (e.removes && st.lampsDown.has(node))
    return `Held back: an earlier batch on node ${node} did not land, so no lamp is taken out of a channel there.`
  return null
}

function busy(s: Settled): boolean {
  return s.message === 'cluster_lamps_in_progress' && (s.verdict === 'refused' || s.verdict === 'failed')
}

async function sendLamps(node: number, entries: LampEntry[], ports: ApplyPorts): Promise<Settled> {
  const keys = entries.map((e) => e.key)
  let s = await settle(() => ports.lamps(node, entries.map((e) => e.channel)), node, keys, ports)
  for (let i = 0; i < BUSY_RETRIES && busy(s); i += 1) {
    await ports.sleep(BUSY_RETRY_MS)
    s = await settle(() => ports.lamps(node, entries.map((e) => e.channel)), node, keys, ports)
  }
  return s
}

async function restoreLinks(entries: LampEntry[], node: number, ports: ApplyPorts, st: RunState) {
  for (const e of entries) {
    if (!e.restore) continue
    const label = localLabel('channel', e.restore.local)
    const base: Base = { key: e.key, item: e.item.replace(' lamps ', ' part '), node, what: 'step' }
    const s = await settle(() => ports.link('channel', node, e.restore!.local, e.restore!.body), node, [e.key], ports)
    const text = LANDED.has(s.verdict)
      ? `No group was taken, so ${label} is linked to ${recordLabel('channel', e.channel.number)} again, as it was.`
      : s.verdict === 'unknown'
        ? `Linking ${label} again was sent: ${s.text}`
        : `${label} could not be linked again: ${s.text}`
    st.out.push(outcome(base, { ...s, verdict: LANDED.has(s.verdict) ? 'restored' : s.verdict }, text))
  }
}

async function runLamps(step: Extract<Step, { op: 'lamps' }>, ports: ApplyPorts, st: RunState, names: Names) {
  const node = step.node
  const go: LampEntry[] = []
  for (const e of step.entries) {
    const hold = lampsHold(e, node, st)
    if (hold) st.out.push(held({ key: e.key, item: e.item, node, what: 'lamps' }, hold))
    else go.push(e)
  }
  if (go.length === 0) return
  const s = await sendLamps(node, go, ports)
  if (!LANDED.has(s.verdict)) st.lampsDown.add(node)
  const relay = s.op?.type === 'cluster_relay'
  for (const e of go) {
    const base: Base = { key: e.key, item: e.item, node, what: 'lamps' }
    if (s.verdict === 'done' && relay) st.out.push(outcome(base, s, relayedLampsText(node)))
    else if (s.verdict !== 'done' || relay) st.out.push(outcome(base, s))
    else st.out.push({ ...outcome(base, s), ...lampsReport(e, s.op, (id) => names(node, id)) })
  }
  if (s.verdict !== 'unknown' && !LANDED.has(s.verdict)) await restoreLinks(go, node, ports, st)
}

export async function runApply(plan: Plan, ports: ApplyPorts, names: Names = (node, id) => `N${node}·VL${id}`): Promise<Outcome[]> {
  const st: RunState = { stuck: new Set(), lampsDown: new Set(), out: [] }
  const links = new Map(plan.steps.flatMap((s) => (s.op === 'link' ? [[s.key, s.local] as const] : [])))
  for (const step of plan.steps) {
    if (step.op === 'lamps') await runLamps(step, ports, st, names)
    else await runSingle(step, ports, st, links)
  }
  return st.out
}

function governs(draft: Draft, what: keyof Layer, key: string): What {
  if (what === 'parts' && draft.parts[key]?.auto) return 'lamps'
  return what === 'names' ? 'name' : what === 'parts' ? 'part' : 'lamps'
}

type Fate = 'keep' | 'land' | 'pend' | 'drop'

function fateOf(outs: Outcome[]): Fate {
  if (outs.length === 0) return 'keep'
  if (outs.some((o) => o.stale)) return 'drop'
  if (outs.some((o) => !LANDED.has(o.verdict) && o.verdict !== 'unknown')) return 'keep'
  if (outs.some((o) => o.verdict === 'unknown')) return 'pend'
  return 'land'
}

export function draftAfter(draft: Draft, outcomes: Outcome[]): Draft {
  const next: Draft = {
    names: {},
    parts: {},
    lamps: {},
    pending: { names: { ...draft.pending.names }, parts: { ...draft.pending.parts }, lamps: { ...draft.pending.lamps } },
    notes: { ...draft.notes },
  }
  for (const what of ['names', 'parts', 'lamps'] as const) {
    for (const [key, value] of Object.entries(draft[what])) {
      const by = governs(draft, what, key)
      const outs = outcomes.filter((o) => o.key === key && o.what === by)
      const fate = fateOf(outs)
      if (fate === 'keep' || fate === 'pend') (next[what] as Record<string, unknown>)[key] = value
      if (fate === 'land') (next.pending[what] as Record<string, unknown>)[key] = value
      if (fate === 'pend') next.notes[`${what}:${key}`] = unknownText(what === 'names' ? homeOf(keyNumber(key)) : keyNode(key))
      else if (outs.length > 0) delete next.notes[`${what}:${key}`]
    }
  }
  return next
}

export interface FieldErr {
  text: string
  remedy: Remedy | null
}

export function fieldErrors(outcomes: Outcome[]): Record<string, Partial<Record<What, FieldErr>>> {
  const out: Record<string, Partial<Record<What, FieldErr>>> = {}
  for (const o of outcomes) {
    if (LANDED.has(o.verdict) || o.verdict === 'unknown') continue
    const at = out[o.key] ?? {}
    if (!at[o.what]) at[o.what] = { text: o.text, remedy: o.remedy }
    out[o.key] = at
  }
  return out
}

export function outcomesOf(outcomes: Outcome[], key: string): Outcome[] {
  return outcomes.filter((o) => o.key === key)
}

export function removeStep(kind: Kind, key: string, item: string, node: number, local: number): Plan['steps'][number] {
  return { op: 'unlink', key, item, node, what: 'part', kind, local }
}

export function removeMayHaveLanded(out: Outcome[]): boolean {
  return out.length > 0 && out.every((o) => LANDED.has(o.verdict) || o.verdict === 'unknown')
}

export function relayedLampsText(node: number): string {
  return `Accepted by node ${node}: it writes the lamps on its gear, and its next announcement shows them.`
}

export function removedText(taken: boolean, label: string): string {
  return taken
    ? `Removed: ${label} is free again and its lamps were taken out of it on the gear.`
    : `Unlinked: ${label} stays an ordinary group, with its lamps.`
}

function removedReport(o: Outcome, op: Operation | null, taken: boolean, label: string, step: Step, me: number, names: Names): Outcome {
  if (!taken) return { ...o, text: removedText(false, label) }
  if (step.node !== me) return { ...o, text: `Accepted by node ${step.node}: it frees ${label} and takes its lamps out of it on its gear; its next announcement shows the part gone.` }
  const r = op?.result
  const failed = ((r?.failed ?? []) as GroupApplyOutcome[]).map((c) => cellLine(c, (id) => names(step.node, id)))
  const waiting = ((r?.waiting ?? []) as GroupApplyOutcome[]).map((c) => names(step.node, c.virtual_lamp_id))
  if (failed.length === 0 && waiting.length === 0) return { ...o, text: removedText(true, label) }
  const wait = waiting.length ? ` ${waiting.join(', ')} waiting: the gear has not confirmed leaving ${label} yet.` : ''
  const fail = failed.length ? ` ${failed.join('; ')}.` : ''
  return { ...o, verdict: failed.length ? 'partial' : 'waiting', text: `${label} is free in the registry.${wait}${fail}` }
}

export async function runRemove(step: Step, taken: boolean, label: string, me: number, ports: ApplyPorts, names: Names = (node, id) => `N${node}·VL${id}`): Promise<Outcome[]> {
  let last: Operation | null = null
  const watched: ApplyPorts = {
    ...ports,
    follow: async (accepted, onUpdate) => {
      last = await ports.follow(accepted, onUpdate)
      return last
    },
  }
  const out = await runApply({ steps: [step], me }, watched, names)
  return out.map((o) => (o.verdict === 'done' ? removedReport(o, last, taken, label, step, me, names) : o))
}
