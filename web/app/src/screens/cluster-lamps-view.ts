import type {
  ClusterLamp,
  ClusterLampAddress,
  ClusterLampsNode,
  ClusterNodeLamps,
  ClusterStatus,
  TargetStateRequest,
} from '../api/types.js'
import { addressMatches } from './cluster-inputs-view.js'
import { ageText, nodeHref, refusalOf } from './cluster-view.js'

export type LampsRead =
  | { kind: 'pending'; at: number }
  | { kind: 'read'; data: ClusterNodeLamps; at: number }
  | { kind: 'absent'; at: number }
  | { kind: 'failed'; at: number }

export const LAMPS_PENDING: LampsRead = { kind: 'pending', at: 0 }

export const LAMPS_NOT_READ = 'not read · the list could not be read from this node'
export const NO_LAMP_ANNOUNCED = 'no lamp announced'
export const NO_OWN_LAMP = 'no virtual lamp'
export const NO_CHANGE_MS = 4000
export const NOT_SHARED_CHIP = 'read-only · not a cluster lamp'
export const NOT_SHARED_HINT_TAIL = ' to make a lamp a cluster lamp.'
const VIRTUAL_LAMPS_ROUTE = '#/lamps'

export type LampShown =
  | { kind: 'state' }
  | { kind: 'unknown'; why: string }
  | { kind: 'unbound'; why: string }

export type LampControl = 'controls' | 'unbound' | 'not_shared'

export interface LampView {
  shown: LampShown
  control: LampControl
  ruleButton: boolean
  commandable: boolean
  level: number | null
  age: string | null
}

export interface LampRow {
  key: string
  node: number
  lamp: ClusterLamp
  address: string
  name: string
  view: LampView
}

export interface LampGroup {
  node: number
  head: string
  note: string
  stale: boolean
  searched: boolean
  rows: LampRow[]
}

export interface GroupCtx {
  me: number
  readOnly: boolean
  status: ClusterStatus | null
  summary: ClusterLampsNode[] | null
  summaryAt: number
  now: number
}

export function lampAddress(node: number, adapter: number, lamp: number): string {
  const bus = adapter === 0 ? '' : `A${adapter}·`
  return `N${node}·${bus}VL${lamp}`
}

export function lampKey(a: ClusterLampAddress): string {
  return `${a.node}:${a.adapter}:${a.lamp}`
}

export function nodeSilent(node: number, me: number, status: ClusterStatus | null): boolean {
  if (node === me) return false
  return status?.nodes.find((n) => n.node === node)?.heard === false
}

function shownOf(lamp: ClusterLamp, silent: boolean, stale: boolean): LampShown {
  const node = lamp.cluster_address.node
  if (!lamp.bound) return { kind: 'unbound', why: `not bound on node ${node}` }
  if (silent) return { kind: 'unknown', why: `node ${node} silent` }
  if (stale) return { kind: 'unknown', why: `node ${node} not heard` }
  const power = lamp.state.power
  if (power !== 'on' && power !== 'off') return { kind: 'unknown', why: 'not observed since its node started' }
  return { kind: 'state' }
}

export function answering(lamp: ClusterLamp): boolean {
  return lamp.state.error === null
}

function knownLevel(lamp: ClusterLamp, shown: LampShown): number | null {
  if (shown.kind !== 'state' || !answering(lamp)) return null
  if (lamp.state.power === 'off') return 0
  return lamp.state.level
}

export interface ViewCtx {
  me: number
  readOnly: boolean
  silent: boolean
  stale?: boolean
  readAt: number
  now: number
}

function controlOf(lamp: ClusterLamp, own: boolean): LampControl {
  if (!lamp.bound) return 'unbound'
  if (!own && !lamp.shared) return 'not_shared'
  return 'controls'
}

export function lampView(lamp: ClusterLamp, ctx: ViewCtx): LampView {
  const stale = ctx.stale === true || lamp.source === 'stale'
  const shown = shownOf(lamp, ctx.silent, stale)
  const own = lamp.cluster_address.node === ctx.me
  const control = controlOf(lamp, own)
  const commandable = !ctx.readOnly && control === 'controls' && !ctx.silent && !stale
  const observed = lamp.observation_age_ms
  const age =
    own || shown.kind !== 'state' || observed === null ? null : ageText(observed + Math.max(0, ctx.now - ctx.readAt))
  return { shown, control, ruleButton: lamp.bound, commandable, level: knownLevel(lamp, shown), age }
}

function nodeHead(node: number, ctx: GroupCtx): string {
  if (node === ctx.me) return `Node ${node} · this node`
  const board = ctx.status?.nodes.find((n) => n.node === node)?.board
  return board ? `Node ${node} · ${board}` : `Node ${node}`
}

function count(n: number, one: string, many: string): string {
  return n === 1 ? `1 ${one}` : `${n} ${many}`
}

function silentAge(node: number, ctx: GroupCtx, silent: boolean): string {
  const sn = ctx.status?.nodes.find((n) => n.node === node)
  if (silent && sn) return `silent ${ageText(sn.age_ms)}`
  const row = ctx.summary?.find((n) => n.node === node)
  const age = row?.age_ms != null ? ageText(row.age_ms + Math.max(0, ctx.now - ctx.summaryAt)) : null
  if (silent) return age ? `silent ${age}` : 'silent'
  return age ? `not heard · last set ${age}` : 'not heard'
}

function updatedText(node: number, ctx: GroupCtx): string {
  if (node === ctx.me) return ''
  const age = ctx.summary?.find((n) => n.node === node)?.age_ms
  return age == null ? '' : ` · updated ${ageText(age + Math.max(0, ctx.now - ctx.summaryAt))}`
}

function readNote(node: number, rows: LampRow[], ctx: GroupCtx, silent: boolean, stale: boolean): string {
  const lamps = count(rows.length, 'lamp', 'lamps')
  if (silent || stale) return `${silentAge(node, ctx, silent)} · ${lamps}, state not known`
  if (rows.length === 0) return node === ctx.me ? NO_OWN_LAMP : NO_LAMP_ANNOUNCED
  const lit = rows.filter((r) => r.view.shown.kind === 'state' && r.lamp.state.power === 'on' && answering(r.lamp)).length
  const unknown = rows.filter((r) => r.view.shown.kind === 'unknown').length
  const gaps = unknown > 0 ? ` · ${unknown} not known` : ''
  return `${lamps} · ${lit} lit${gaps}${updatedText(node, ctx)}`
}

export function lampGroup(node: number, read: LampsRead, ctx: GroupCtx): LampGroup {
  const head = nodeHead(node, ctx)
  const unread = { node, head, stale: false, searched: false, rows: [] }
  if (read.kind === 'pending') return { ...unread, note: 'reading…' }
  if (read.kind === 'absent') return { ...unread, note: node === ctx.me ? NO_OWN_LAMP : NO_LAMP_ANNOUNCED }
  if (read.kind === 'failed') return { ...unread, note: LAMPS_NOT_READ }
  const silent = nodeSilent(node, ctx.me, ctx.status)
  const setStale = node !== ctx.me && read.data.source === 'stale'
  const stale = silent || setStale
  const vctx = { me: ctx.me, readOnly: ctx.readOnly, silent, stale: setStale, readAt: read.at, now: ctx.now }
  const rows = read.data.lamps.map((lamp) => {
    const a = lamp.cluster_address
    return {
      key: lampKey(a),
      node,
      lamp,
      address: lampAddress(a.node, a.adapter, a.lamp),
      name: lamp.name,
      view: lampView(lamp, vctx),
    }
  })
  return { node, head, note: readNote(node, rows, ctx, silent, setStale), stale, searched: true, rows }
}

export function lampNodes(me: number, status: ClusterStatus | null, summary: ClusterLampsNode[] | null): number[] {
  const all = [me, ...(status?.nodes ?? []).map((n) => n.node), ...(summary ?? []).map((n) => n.node)]
  return [...new Set(all)].sort((a, b) => a - b)
}

export function movedLampNodes(before: ClusterLampsNode[] | null, after: ClusterLampsNode[]): number[] {
  const seen = new Map((before ?? []).map((n) => [n.node, n]))
  const kept = new Set(after.map((n) => n.node))
  const moved = after
    .filter((n) => {
      const was = seen.get(n.node)
      if (!was) return true
      return was.state_set !== n.state_set || was.info_set !== n.info_set || was.source !== n.source || was.lamps !== n.lamps
    })
    .map((n) => n.node)
  const dropped = [...seen.keys()].filter((node) => !kept.has(node))
  return [...moved, ...dropped].sort((a, b) => a - b)
}

export function lampRowMatches(row: LampRow, query: string): boolean {
  const q = query.trim().toLowerCase()
  if (q === '') return true
  return row.name.toLowerCase().includes(q) || addressMatches(row.address, q)
}

export function filterLampGroups(groups: LampGroup[], query: string): LampGroup[] {
  if (query.trim() === '') return groups
  return groups
    .map((g) => ({ ...g, rows: g.rows.filter((r) => lampRowMatches(r, query)) }))
    .filter((g) => g.rows.length > 0 || !g.searched)
}

export function lampTotals(groups: LampGroup[]): string {
  const lamps = groups.reduce((n, g) => n + g.rows.length, 0)
  const nodes = groups.filter((g) => g.rows.length > 0).length
  return `${count(lamps, 'lamp', 'lamps')} on ${count(nodes, 'node', 'nodes')}`
}

export interface Sent {
  at: number
  node: number
  body: TargetStateRequest
}

export type Follow = 'waiting' | 'followed' | 'no_change'

function sameRgb(body: TargetStateRequest, lamp: ClusterLamp): boolean {
  const want = body.rgb ?? body.rgbwaf
  const have = lamp.state.rgb
  return !!want && !!have && want.r === have.r && want.g === have.g && want.b === have.b
}

function colourReached(body: TargetStateRequest, lamp: ClusterLamp): boolean {
  if (body.color_temperature_kelvin !== undefined) return lamp.state.color_temperature_kelvin === body.color_temperature_kelvin
  if (body.rgb || body.rgbwaf) return sameRgb(body, lamp)
  return true
}

export function targetReached(body: TargetStateRequest, lamp: ClusterLamp): boolean {
  if (lamp.source === 'stale' || !lamp.bound || body.recall !== undefined) return false
  const power = lamp.state.power
  if (body.power === 'off') return power === 'off'
  const levelOk = body.level === undefined || lamp.state.level === body.level
  const powerOk = body.power === undefined ? body.level === undefined || power === 'on' : power === 'on'
  return powerOk && levelOk && colourReached(body, lamp)
}

export function observedAfter(lamp: ClusterLamp, readAt: number, sentAt: number): boolean {
  const age = lamp.observation_age_ms
  return age !== null && lamp.source !== 'stale' && readAt - age > sentAt
}

export function followOf(sent: Sent, lamp: ClusterLamp | undefined, readAt: number, now: number): Follow {
  if (lamp && readAt > sent.at && (targetReached(sent.body, lamp) || observedAfter(lamp, readAt, sent.at))) return 'followed'
  if (now - sent.at < NO_CHANGE_MS || readAt < sent.at + NO_CHANGE_MS) return 'waiting'
  return 'no_change'
}

export function noChangeText(node: number): string {
  return `Sent · no change seen on node ${node} yet.`
}

export function openNodeText(node: number): string {
  return `Open node ${node}`
}

export function nodeLampsHref(status: ClusterStatus | null, node: number): string | null {
  const sn = status?.nodes.find((n) => n.node === node)
  return sn ? `${nodeHref(sn)}${VIRTUAL_LAMPS_ROUTE}` : null
}

export interface ErrorShape {
  status?: number
  code?: string
  message?: string
}

const SETTINGS_CAUSES: ReadonlySet<string> = new Set(['cluster_off', 'cluster_no_address', 'cluster_not_running'])

export type LampOutcome =
  | { kind: 'done' }
  | { kind: 'sent' }
  | { kind: 'ignored' }
  | { kind: 'refused'; text: string; settings: boolean; gone: boolean }

export type LampSend = (node: number, lamp: number, body: TargetStateRequest) => Promise<unknown>

function errorShape(e: unknown): ErrorShape {
  return typeof e === 'object' && e !== null ? (e as ErrorShape) : { message: String(e) }
}

export function refusedOutcome(e: unknown): LampOutcome {
  const { status, code, message } = errorShape(e)
  if (status === 409 && code === 'superseded') return { kind: 'ignored' }
  if (code === undefined) return { kind: 'refused', text: message ?? 'the request failed', settings: false, gone: false }
  const text = refusalOf(status, code, message ?? code, 'lamps').text
  const settings = status === 409 && SETTINGS_CAUSES.has(message ?? '')
  return { kind: 'refused', text, settings, gone: status === 404 }
}

export async function sendLamp(send: LampSend, me: number, a: ClusterLampAddress, body: TargetStateRequest): Promise<LampOutcome> {
  try {
    await send(a.node, a.lamp, body)
    return a.node === me ? { kind: 'done' } : { kind: 'sent' }
  } catch (e) {
    return refusedOutcome(e)
  }
}

export function levelTarget(level: number): TargetStateRequest {
  return level === 0 ? { power: 'off' } : { power: 'on', level }
}

export interface Pick {
  key: string
  address: ClusterLampAddress
  label: string
  name: string
  commandable: boolean
  why: string
}

export type Verdict = 'done' | 'sent' | 'refused' | 'skipped'

export interface PickOutcome {
  key: string
  item: string
  verdict: Verdict
  text: string
}

export function verbOf(body: TargetStateRequest): string {
  if (body.power === 'off') return 'off'
  if (body.level !== undefined) return `level ${body.level}`
  return 'on'
}

function doneText(body: TargetStateRequest): string {
  if (body.power === 'off') return 'switched off'
  if (body.level !== undefined) return `set to level ${body.level}`
  return 'switched on'
}

function pickOutcome(pick: Pick, item: string, body: TargetStateRequest, out: LampOutcome): PickOutcome {
  const base = { key: pick.key, item }
  if (out.kind === 'done') return { ...base, verdict: 'done', text: doneText(body) }
  if (out.kind === 'sent')
    return { ...base, verdict: 'sent', text: `sent to node ${pick.address.node}; its row says if the lamp does not follow` }
  if (out.kind === 'ignored') return { ...base, verdict: 'refused', text: 'Replaced by a later command to the same lamp.' }
  return { ...base, verdict: 'refused', text: out.text }
}

export async function runSelection(
  picks: Pick[],
  body: TargetStateRequest,
  send: LampSend,
  me: number,
  onSent: (pick: Pick) => void = () => undefined,
): Promise<PickOutcome[]> {
  const verb = verbOf(body)
  const out: PickOutcome[] = []
  for (const pick of picks) {
    const item = `${pick.label} ${verb}`
    if (!pick.commandable) {
      out.push({ key: pick.key, item, verdict: 'skipped', text: `not sent: ${pick.why}` })
      continue
    }
    const result = await sendLamp(send, me, pick.address, body)
    if (result.kind === 'sent') onSent(pick)
    out.push(pickOutcome(pick, item, body, result))
  }
  return out
}

export function skipWhy(row: LampRow): string {
  if (row.view.shown.kind === 'unbound') return `the lamp is ${row.view.shown.why}`
  if (row.view.control === 'not_shared') return `the lamp is not a cluster lamp of node ${row.node}`
  if (row.view.shown.kind === 'unknown' && !row.view.commandable) {
    return `${row.view.shown.why.replace(/^node (\d+) /, 'node $1 is ')}, its lamps' state is not known`
  }
  return 'this board sends nothing'
}

export function selectionLine(names: string[]): string {
  const shown = names.slice(0, 3).join(', ')
  return names.length > 3 ? `${shown} and ${names.length - 3} more` : shown
}
