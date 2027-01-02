import { useEffect, useRef, useState } from 'preact/hooks'
import { ApiError, api } from '../api/client'
import type { ClusterLamp, ClusterLamps, ClusterLampsNode, ClusterRecordItem, ClusterStatus, TargetStateRequest } from '../api/types'
import type { WsEvent } from '../api/ws'
import { LampColour } from '../components/lamp-colour'
import { BlindLevel, Chip, LampState, LevelSlider } from '../components/ui'
import { useLive, useTick } from '../hooks'
import { later } from '../later'
import { ObservedElsewhere } from '../observation'
import { coalesced, newerRead } from './cluster-inputs-view'
import {
  type LampGroup,
  type LampOutcome,
  type LampRow,
  type LampsRead,
  LAMPS_PENDING,
  NO_CHANGE_MS,
  NOT_SHARED_CHIP,
  NOT_SHARED_HINT_TAIL,
  type Pick,
  type PickOutcome,
  type Sent,
  filterLampGroups,
  followOf,
  lampGroup,
  lampNodes,
  lampTotals,
  levelTarget,
  movedLampNodes,
  noChangeText,
  nodeLampsHref,
  openNodeText,
  runSelection,
  selectionLine,
  sendLamp,
  skipWhy,
} from './cluster-lamps-view'
import { useNewNodes } from './cluster-shared'
import { RuleButton } from './rule-button'
import { nav } from '../router'

const SETTINGS_HREF = '#/settings/cluster'
const LAMPS_FRAME = 'ClusterLamps'
const HTTP_NOT_FOUND = 404
const TICK_MS = 1000
const COLUMNS = 6
const CHECK_SLACK_MS = 250

interface Summary {
  nodes: ClusterLampsNode[]
  at: number
}

async function readLampsNode(node: number): Promise<LampsRead> {
  const at = Date.now()
  try {
    return { kind: 'read', data: await api.clusterNodeLamps(node), at }
  } catch (e) {
    return e instanceof ApiError && e.status === HTTP_NOT_FOUND ? { kind: 'absent', at } : { kind: 'failed', at }
  }
}

function useSummary() {
  const [summary, setSummary] = useState<Summary | null>(null)
  const ref = useRef<Summary | null>(null)
  const take = (nodes: ClusterLampsNode[], at: number): number[] => {
    if (ref.current && ref.current.at > at) return []
    const moved = movedLampNodes(ref.current?.nodes ?? null, nodes)
    ref.current = { nodes, at }
    setSummary(ref.current)
    return moved
  }
  return { summary, ref, take }
}

function useLampsFeed(me: number, status: ClusterStatus | null) {
  const [reads, setReads] = useState<Record<number, LampsRead>>({})
  const { summary, ref, take } = useSummary()
  const nodes = lampNodes(me, status, summary?.nodes ?? null)
  const nodesRef = useRef(nodes)
  nodesRef.current = nodes
  const fetchNodes = async (list: number[]) => {
    const got = await Promise.all(list.map(readLampsNode))
    setReads((now) => {
      const next = { ...now }
      list.forEach((n, i) => (next[n] = newerRead(now[n], got[i])))
      return next
    })
  }
  const meRef = useRef(me)
  meRef.current = me
  const refetchOwn = useRef(coalesced(() => fetchNodes([meRef.current]))).current
  const pollAll = async () => {
    const at = Date.now()
    const read = await api.clusterLamps().catch(() => null)
    if (read) take(read.nodes, at)
    await fetchNodes(lampNodes(meRef.current, status, ref.current?.nodes ?? null))
  }
  const onEvent = (event: WsEvent): boolean => {
    if (event.type === LAMPS_FRAME && event.payload) {
      const moved = take((event.payload as ClusterLamps).nodes, Date.now())
      if (moved.length > 0) void fetchNodes(moved)
    } else if (event.channel === 'virtual_lamps') {
      refetchOwn()
    }
    return true
  }
  useLive(pollAll, ['cluster', 'virtual_lamps'], { onEvent, deps: [me] })
  useNewNodes(nodes, (fresh) => void fetchNodes(fresh))
  return { nodes, reads, summary, refetch: (node: number) => void fetchNodes([node]) }
}

interface RowErr {
  text: string
  settings: boolean
}

interface Ctx {
  me: number
  readOnly: boolean
  now: number
  reads: Record<number, LampsRead>
  sent: Record<string, Sent>
  errs: Record<string, RowErr>
  selected: Set<string>
  toggle: (key: string) => void
  command: (row: LampRow, body: TargetStateRequest) => Promise<boolean>
  channelName: (n: number) => string
  lampsHref: (node: number) => string | null
}

const MARK_WORD = { written: '', waiting: 'waiting', leaving: 'leaving' } as const

function Channels({ ctx, lamp }: { ctx: Ctx; lamp: ClusterLamp }) {
  if (lamp.channels.length === 0) return <span class="unit">—</span>
  return (
    <>
      {[...lamp.channels]
        .sort((a, b) => a.number - b.number)
        .map((c) => (
          <a key={c.number} class="chchip" href={`#/cluster/channels/${c.number}`}>
            CH{c.number} <b>{ctx.channelName(c.number)}</b>
            {MARK_WORD[c.mark] && <span class="mk">{MARK_WORD[c.mark]}</span>}
          </a>
        ))}
    </>
  )
}

function readAtOf(ctx: Ctx, node: number): number {
  return ctx.reads[node]?.at ?? 0
}

function noChange(ctx: Ctx, row: LampRow): boolean {
  const sent = ctx.sent[row.key]
  return !!sent && followOf(sent, row.lamp, readAtOf(ctx, row.node), ctx.now) === 'no_change'
}

function StateOf({ row, own }: { row: LampRow; own: boolean }) {
  const { shown, age } = row.view
  if (shown.kind !== 'state')
    return (
      <span class="lampstate unknown">
        <span class="lampdot" />
        <span class="lamplv">{shown.kind === 'unbound' ? 'no device' : 'not known'}</span>
        <span class="lampcq">{shown.why}</span>
      </span>
    )
  const cell = <LampState state={row.lamp.state} />
  return (
    <>
      {own ? cell : <ObservedElsewhere>{cell}</ObservedElsewhere>}
      {age && <span class="unit"> · {age}</span>}
    </>
  )
}

function Level({ ctx, row, stuck }: { ctx: Ctx; row: LampRow; stuck: boolean }) {
  const off = !row.view.commandable
  const label = `Level of ${row.address}`
  if (row.view.level === null)
    return <BlindLevel label={row.address} off={off} onLevel={(level) => void ctx.command(row, levelTarget(level))} />
  return (
    <LevelSlider
      key={`${row.view.level}:${stuck ? 'stuck' : 'live'}`}
      readout
      mini
      label={label}
      disabled={off}
      value={row.view.level}
      onCommit={(level) => ctx.command(row, levelTarget(level))}
    />
  )
}

function NotShared({ ctx, node }: { ctx: Ctx; node: number }) {
  const href = ctx.lampsHref(node)
  return (
    <>
      <Chip cls="muted">{NOT_SHARED_CHIP}</Chip>{' '}
      <span class="unit notshared">
        {href ? (
          <a href={href} target="_blank" rel="noopener noreferrer">
            {openNodeText(node)}
          </a>
        ) : (
          openNodeText(node)
        )}
        {NOT_SHARED_HINT_TAIL}
      </span>
    </>
  )
}

function Control({ ctx, row, stuck }: { ctx: Ctx; row: LampRow; stuck: boolean }) {
  if (row.view.control === 'unbound') return <span class="unit">bound on the node's Virtual lamps screen</span>
  if (row.view.control === 'not_shared') return <NotShared ctx={ctx} node={row.node} />
  const off = !row.view.commandable
  const send = (body: TargetStateRequest) => void ctx.command(row, body)
  return (
    <>
      <div class="lampctl">
        <button class="btn sm" disabled={off} onClick={() => send({ power: 'on' })}>
          On
        </button>
        <button class="btn sm" disabled={off} onClick={() => send({ power: 'off' })}>
          Off
        </button>
        <Level ctx={ctx} row={row} stuck={stuck} />
      </div>
      {row.view.shown.kind === 'state' && (
        <LampColour
          block="lampctl"
          compact
          disabled={off}
          capabilities={row.lamp.capabilities}
          state={row.lamp.state}
          range={row.lamp.color_temperature_range}
          onTarget={(body) => ctx.command(row, body)}
        />
      )}
    </>
  )
}

function RowNotes({ ctx, row, stuck }: { ctx: Ctx; row: LampRow; stuck: boolean }) {
  const err = ctx.errs[row.key]
  return (
    <>
      {err && (
        <tr class="rowerr">
          <td />
          <td colSpan={COLUMNS - 1} role="alert">
            Not sent: {err.text}
            {err.settings && (
              <>
                {' '}
                <a href={SETTINGS_HREF}>Cluster settings</a>
              </>
            )}
          </td>
        </tr>
      )}
      {stuck && (
        <tr class="rownote">
          <td />
          <td colSpan={COLUMNS - 1} role="status">
            {noChangeText(row.node)}
          </td>
        </tr>
      )}
    </>
  )
}

function Row({ ctx, row, faded }: { ctx: Ctx; row: LampRow; faded: boolean }) {
  const stuck = noChange(ctx, row)
  const label = row.name || 'unnamed'
  return (
    <>
      <tr class={faded ? 'lastheard' : undefined}>
        <td class="pick">
          <input
            type="checkbox"
            aria-label={`Select ${row.address} ${label}`}
            checked={ctx.selected.has(row.key)}
            disabled={!row.view.commandable}
            onChange={() => ctx.toggle(row.key)}
          />
        </td>
        <td class="num">{row.address}</td>
        <td class="nm-col">{row.name ? <span class="nm">{row.name}</span> : <span class="nm name-faint">— unnamed</span>}</td>
        <td class="chans">
          <Channels ctx={ctx} lamp={row.lamp} />
        </td>
        <td class="state-col">
          <StateOf row={row} own={row.node === ctx.me} />
        </td>
        <td class="acts-col">
          <Control ctx={ctx} row={row} stuck={stuck} />
          {row.view.ruleButton && (
            <RuleButton target={{ kind: 'lamp', node: row.node, lamp: row.lamp.cluster_address.lamp, adapter: row.lamp.cluster_address.adapter }} name={row.name} />
          )}
        </td>
      </tr>
      <RowNotes ctx={ctx} row={row} stuck={stuck} />
    </>
  )
}

function Group({ ctx, group }: { ctx: Ctx; group: LampGroup }) {
  return (
    <>
      <tr class="group-row">
        <td colSpan={COLUMNS}>
          {group.head}
          <span class="unit">{group.note}</span>
        </td>
      </tr>
      {group.rows.map((r) => (
        <Row key={r.key} ctx={ctx} row={r} faded={group.stale} />
      ))}
    </>
  )
}

function LampsTable({ ctx, groups, query }: { ctx: Ctx; groups: LampGroup[]; query: string }) {
  return (
    <div class="card">
      <div class="table-wrap">
        <table class="ctable">
          <thead>
            <tr>
              <th />
              <th>Lamp</th>
              <th>Name</th>
              <th>Channels</th>
              <th>State</th>
              <th class="acts-col">Control</th>
            </tr>
          </thead>
          <tbody>
            {groups.map((g) => (
              <Group key={g.node} ctx={ctx} group={g} />
            ))}
          </tbody>
        </table>
      </div>
      {query.trim() !== '' && groups.every((g) => g.rows.length === 0) && (
        <div class="empty">No lamp of the nodes read matches “{query.trim()}”.</div>
      )}
    </div>
  )
}

const VERDICT_CHIP: Record<PickOutcome['verdict'], string> = { done: 'ok', sent: 'muted', refused: 'err', skipped: 'muted' }

function PickOutcomes({ outcomes, onClose }: { outcomes: PickOutcome[] | null; onClose: () => void }) {
  if (!outcomes || outcomes.length === 0) return null
  return (
    <div class="outcomes" role="status">
      {outcomes.map((o) => (
        <div class="planrow" key={o.key}>
          <span class="mono">{o.item}</span>
          <span class="what">{o.text}</span>
          <Chip cls={VERDICT_CHIP[o.verdict]}>{o.verdict}</Chip>
        </div>
      ))}
      <div class="planrow">
        <span class="mono" />
        <span class="what" />
        <button class="btn sm ghost" onClick={onClose}>
          Close
        </button>
      </div>
    </div>
  )
}

export type AddToChannel = (number: number, lamps: ClusterLamp[]) => { added: string[]; skipped: string[] }

interface BarProps {
  picks: Pick[]
  busy: boolean
  channels: ClusterRecordItem[]
  lamps: (keys: string[]) => ClusterLamp[]
  onRun: (body: TargetStateRequest) => void
  onClear: () => void
  onAdd: AddToChannel | null
}

function AddStrip({ p, onClose }: { p: BarProps; onClose: () => void }) {
  const [number, setNumber] = useState<number | null>(p.channels[0]?.number ?? null)
  const [skipped, setSkipped] = useState<string[]>([])
  const add = () => {
    if (number === null || !p.onAdd) return
    const out = p.onAdd(number, p.lamps(p.picks.map((x) => x.key)))
    if (out.added.length === 0) return setSkipped(out.skipped)
    nav(`/cluster/channels/${number}`)
  }
  return (
    <div class="footer-bar">
      <span class="n">
        <b>{p.picks.length}</b> selected · add to
      </span>
      <select class="sel" aria-label="Channel to add the selected lamps to" value={number ?? ''}
        onChange={(e) => setNumber(Number(e.currentTarget.value))}>
        {p.channels.map((c) => (
          <option key={c.number} value={c.number}>
            CH{c.number} · {c.name}
          </option>
        ))}
      </select>
      <button class="btn sm primary" disabled={number === null} onClick={add}>
        Add to the draft
      </button>
      {skipped.length > 0 && <span class="unit">Nothing added: {skipped.join('; ')}</span>}
      <span class="spacer" />
      <button class="btn sm ghost" onClick={onClose}>
        Cancel
      </button>
    </div>
  )
}

function SelectionBar(p: BarProps) {
  const [adding, setAdding] = useState(false)
  if (p.picks.length === 0) return null
  if (adding) return <AddStrip p={p} onClose={() => setAdding(false)} />
  return (
    <div class="footer-bar">
      <span class="n">
        <b>{p.picks.length}</b> selected · {selectionLine(p.picks.map((x) => x.name))}
      </span>
      <button class="btn sm" disabled={p.busy} onClick={() => p.onRun({ power: 'on' })}>
        On
      </button>
      <button class="btn sm" disabled={p.busy} onClick={() => p.onRun({ power: 'off' })}>
        Off
      </button>
      <BlindLevel label="the selected lamps" off={p.busy} onLevel={(level) => p.onRun(levelTarget(level))} />
      {p.onAdd && p.channels.length > 0 && (
        <button class="btn sm" disabled={p.busy} onClick={() => setAdding(true)}>
          Add to channel…
        </button>
      )}
      <span class="spacer" />
      <button class="btn sm ghost" disabled={p.busy} onClick={p.onClear}>
        Clear
      </button>
    </div>
  )
}

function without<T>(map: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _gone, ...rest } = map
  return rest
}

function useCommands(me: number, refetch: (node: number) => void) {
  const [errs, setErrs] = useState<Record<string, RowErr>>({})
  const [sent, setSent] = useState<Record<string, Sent>>({})
  const [checks] = useState(later)
  useEffect(() => checks.forget, [checks])
  const watch = (key: string, node: number, body: TargetStateRequest) => {
    setSent((now) => ({ ...now, [key]: { at: Date.now(), node, body } }))
    checks.after(NO_CHANGE_MS + CHECK_SLACK_MS, () => refetch(node))
  }
  const settle = (key: string, node: number, body: TargetStateRequest, out: LampOutcome): boolean => {
    if (out.kind === 'refused') {
      setErrs((now) => ({ ...now, [key]: { text: out.text, settings: out.settings } }))
      if (out.gone) refetch(node)
      return false
    }
    if (out.kind === 'sent') watch(key, node, body)
    if (out.kind === 'done') refetch(node)
    return true
  }
  const command = async (row: LampRow, body: TargetStateRequest): Promise<boolean> => {
    setErrs((now) => without(now, row.key))
    setSent((now) => without(now, row.key))
    const out = await sendLamp(api.clusterLampTarget, me, row.lamp.cluster_address, body)
    return settle(row.key, row.node, body, out)
  }
  return { errs, sent, setSent, setErrs, command, watch }
}

function useFollowedCleanup(groups: LampGroup[], c: ReturnType<typeof useCommands>, reads: Record<number, LampsRead>) {
  useEffect(() => {
    const rows = new Map(groups.flatMap((g) => g.rows.map((r) => [r.key, r] as const)))
    const done = Object.entries(c.sent).filter(([key, s]) => {
      const row = rows.get(key)
      return row && followOf(s, row.lamp, reads[row.node]?.at ?? 0, Date.now()) === 'followed'
    })
    if (done.length === 0) return
    c.setSent((now) => done.reduce((acc, [key]) => without(acc, key), now))
  }, [reads, c.sent])
}

function useSelection(rows: LampRow[], me: number, c: ReturnType<typeof useCommands>) {
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [outcomes, setOutcomes] = useState<PickOutcome[] | null>(null)
  const [busy, setBusy] = useState(false)
  const byKey = new Map(rows.map((r) => [r.key, r]))
  const picks = [...selected].flatMap((key) => {
    const row = byKey.get(key)
    if (!row) return []
    const label = row.address
    return [{ key, address: row.lamp.cluster_address, label, name: row.name || label, commandable: row.view.commandable, why: skipWhy(row) }]
  })
  const toggle = (key: string) =>
    setSelected((now) => {
      const next = new Set(now)
      if (!next.delete(key)) next.add(key)
      return next
    })
  const run = async (body: TargetStateRequest) => {
    setBusy(true)
    const out = await runSelection(picks, body, api.clusterLampTarget, me, (pick) => c.watch(pick.key, pick.address.node, body))
    setOutcomes(out)
    setBusy(false)
  }
  return { selected, toggle, picks, outcomes, busy, run, clear: () => setSelected(new Set()), close: () => setOutcomes(null) }
}

function OffLamps() {
  return (
    <div class="card">
      <div class="empty">
        The cluster is off, so this node neither announces its lamps nor hears the others'. The lamps of every node
        appear here once it is on; this node's own lamps are on its Virtual lamps screen.
        <br />
        <br />
        <a class="btn sm" href={SETTINGS_HREF}>
          Cluster settings
        </a>
      </div>
    </div>
  )
}

interface TabProps {
  me: number
  on: boolean
  readOnly: boolean
  status: ClusterStatus | null
  channels: ClusterRecordItem[]
  addToChannel: AddToChannel | null
}

export function ClusterLampsTab(p: TabProps) {
  if (!p.on) return <OffLamps />
  return <LampsList {...p} />
}

function LampsList({ me, readOnly, status, channels, addToChannel }: TabProps) {
  const feed = useLampsFeed(me, status)
  const [query, setQuery] = useState('')
  const now = useTick(TICK_MS)
  const gctx = { me, readOnly, status, summary: feed.summary?.nodes ?? null, summaryAt: feed.summary?.at ?? 0, now }
  const groups = feed.nodes.map((n) => lampGroup(n, feed.reads[n] ?? LAMPS_PENDING, gctx))
  const c = useCommands(me, feed.refetch)
  useFollowedCleanup(groups, c, feed.reads)
  const sel = useSelection(groups.flatMap((g) => g.rows), me, c)
  const shown = filterLampGroups(groups, query)
  const channelName = (n: number) => channels.find((r) => r.number === n)?.name ?? ''
  const ctx: Ctx = { me, readOnly, now, reads: feed.reads, sent: c.sent, errs: c.errs, selected: sel.selected, toggle: sel.toggle, command: c.command, channelName, lampsHref: (node: number) => nodeLampsHref(status, node) }
  const rows = new Map(groups.flatMap((g) => g.rows.map((r) => [r.key, r.lamp] as const)))
  const lampsOf = (keys: string[]) => keys.flatMap((k) => (rows.has(k) ? [rows.get(k) as ClusterLamp] : []))
  return (
    <>
      <div class="toolbar">
        <input
          class="search"
          placeholder="Search all nodes by name or address"
          aria-label="Search the lamps of all nodes"
          value={query}
          onInput={(e) => setQuery(e.currentTarget.value)}
        />
        <span class="unit">{lampTotals(shown)}</span>
      </div>
      <PickOutcomes outcomes={sel.outcomes} onClose={sel.close} />
      <LampsTable ctx={ctx} groups={shown} query={query} />
      <p class="hint">Lamps are created, bound and identified on their node's Virtual lamps screen.</p>
      {!readOnly && (
        <SelectionBar picks={sel.picks} busy={sel.busy} channels={channels} lamps={lampsOf} onAdd={addToChannel}
          onRun={(body) => void sel.run(body)} onClear={sel.clear} />
      )}
    </>
  )
}
