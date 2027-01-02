import { Fragment, type ComponentChildren } from 'preact'
import { useEffect, useMemo, useRef, useState } from 'preact/hooks'
import { ApiError, api, awaitOperation } from '../api/client'
import type {
  ClusterChannelKind,
  ClusterLamp,
  ClusterLamps,
  ClusterLampsChannel,
  ClusterLampsNode,
  ClusterNode,
  ClusterNodePart,
  ClusterPartWrite,
  ClusterRecord,
  ClusterRecordItem,
  ClusterStatus,
  Operation,
  TargetStateRequest,
} from '../api/types'
import { statusOnly, useClusterStatus } from '../cluster-feed'
import { BlindLevel, Chip, useConfirmTap } from '../components/ui'
import type { WsEvent } from '../api/ws'
import { Chips } from '../components/chips'
import type { Choice } from '../components/options'
import { ADAPTER } from '../format'
import { useLive } from '../hooks'
import { notify } from '../toast'
import {
  type Draft,
  EMPTY_DRAFT,
  type Kind,
  type LocalInfo,
  type PlanRow,
  type Preset,
  type PresetOutcome,
  blockText,
  deleteKey,
  dropPart,
  dropRecord,
  editName,
  editsOf,
  elsewhereText,
  draftItems,
  draftLine,
  draftOnRead,
  finishKey,
  hasLamps,
  homeName,
  homeCell,
  ignoresChip,
  ignoringNodes,
  keyNumber,
  keyRecord,
  levelBody,
  localLabel,
  localOf,
  nameShown,
  nodePartOf,
  nodesTakingPart,
  offeredLocals,
  orphanName,
  orphansOf,
  partKey,
  partNodes,
  parseRecordNumber,
  presetPlan,
  presetUnit,
  recallsOn,
  recordKey,
  recordLabel,
  retryNonce,
  runPreset,
  sameMark,
  strayFace,
  unreadText,
} from './cluster-records'
import { type Accepted, LANDED, type Outcome, type What, draftAfter, fieldErrors, planApply, removeMayHaveLanded, removeStep, runApply, runRemove } from './cluster-apply'
import { type Ctx, type Errs, type NodeAux, type RowErr, type World, silentNode, statusNode } from './cluster-ctx'
import { NodePart, OpenNode, OutcomeLines, StateMark } from './cluster-parts'
import { RuleButton } from './rule-button'
import { addToChannel } from './cluster-editor-view'
import { ClusterInputsTab } from './cluster-inputs'
import { ClusterLampsTab } from './cluster-lamps'
import { lampAddress, movedLampNodes } from './cluster-lamps-view'
import { NO_REFRESH, type StateRefresh, type Timed, addRefresh, withRefresh } from './cluster-state-refresh'
import { StandbyBanner, refusalFrom, usePeerUrl } from './cluster-shared'
import { useLeaveGuard } from './leave-guard'
import { staysOn } from '../route-hold'
import { type LatestRequestGate, createLatestRequestGate, runLatestRequest } from '../latest-request'
import { blockHolds, blockNote, channelState, channelGaps, switchState } from './cluster-state'
import { nodeHref, nodeLine, notAppliedText, refusalOf, unknownText, unreachableText } from './cluster-view'

const SETTINGS_HREF = '#/settings/cluster'
const SETTINGS_CAUSES = new Set(['cluster_no_address', 'cluster_not_running'])
const TAB_HREF: Record<Kind, string> = { channel: '#/cluster', scene: '#/cluster/scenes' }
const TAB_TITLE: Record<Kind, string> = { channel: 'Channels', scene: 'Scenes' }
const INPUTS_HREF = '#/cluster/inputs'
const LAMPS_HREF = '#/cluster/lamps'
const CARD_TITLE: Record<Kind, string> = { channel: 'Channels', scene: 'Cluster scenes' }
const NEW_LABEL: Record<Kind, string> = { channel: 'New channel', scene: 'New scene' }
const LOCAL_NOUN: Record<Kind, string> = { channel: 'group', scene: 'scene' }

interface PartsRead {
  parts: ClusterNodePart[]
  unread: number[]
}

async function readParts(kind: Kind, nodes: number[], me: number): Promise<PartsRead> {
  const other = (n: number) => api.clusterNodeParts(kind, n).catch(() => null)
  const lists = await Promise.all(nodes.map((n) => (n === me ? api.clusterNodeParts(kind, n) : other(n))))
  return {
    parts: lists.flatMap((l) => l ?? []),
    unread: nodes.filter((_, i) => lists[i] === null),
  }
}

async function readLocals(): Promise<Record<Kind, LocalInfo[]>> {
  const [groups, scenes] = await Promise.all([api.groups(ADAPTER), api.scenes(ADAPTER)])
  return {
    channel: groups.groups.map((g) => ({ id: g.group_id, name: g.name, members: g.member_count_desired })),
    scene: scenes.scenes.map((s) => ({ id: s.scene_id, name: s.name, members: s.row_count_included })),
  }
}

async function readWorld(): Promise<World> {
  const at = Date.now()
  const [settings, read, channel, scene, locals] = await Promise.all([
    api.clusterSettings(),
    api.clusterInfo().catch(() => undefined),
    api.clusterRecords('channel'),
    api.clusterRecords('scene'),
    readLocals(),
  ])
  const me = settings.node_number
  const info = read ?? null
  const [ch, sc] = await Promise.all([
    readParts('channel', partNodes(info, 'channel', me), me),
    readParts('scene', partNodes(info, 'scene', me), me),
  ])
  const mine = (p: ClusterNodePart) => p.node === me
  const own = { channel: ch.parts.filter(mine), scene: sc.parts.filter(mine) }
  const all = { channel: ch.parts, scene: sc.parts }
  const unread = { channel: ch.unread, scene: sc.unread }
  return { at, settings, info, infoUnread: read === undefined, records: { channel, scene }, own, all, unread, locals }
}

function rowErrOf(e: unknown): RowErr {
  const settings = e instanceof ApiError && SETTINGS_CAUSES.has(e.message)
  return { text: refusalFrom(e, 'commands').text, settings }
}

function Unread({ nodes, others, lead }: { nodes: number[]; others: boolean; lead: boolean }) {
  if (nodes.length === 0 && !others) return null
  return (
    <span class="silent" title="these nodes' parts could not be read">
      {lead ? ' · ' : ''}
      {unreadText(nodes, others)}
    </span>
  )
}

function NodesCell({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const unread = ctx.world.unread[ctx.kind]
  if (ctx.kind === 'scene') {
    const recalls = recallsOn('scene', rec.number, ctx.world.all.scene)
    return (
      <td class="nodes">
        {recalls}
        <Unread nodes={unread} others={ctx.world.infoUnread} lead={recalls !== ''} />
      </td>
    )
  }
  if (!hasLamps(rec)) return <td class="nodes">every node</td>
  const nodes = nodesTakingPart(rec.number, ctx.world.all.channel)
  return (
    <td class="nodes">
      {nodes.map((n, i) => (
        <Fragment key={n.node}>
          {i > 0 && ' · '}
          {n.silent ? (
            <span class="silent" title="silent">
              {n.node}
            </span>
          ) : (
            n.node
          )}
        </Fragment>
      ))}
      <Unread nodes={unread} others={ctx.world.infoUnread} lead={nodes.length > 0} />
    </td>
  )
}

function DimControls({ ctx, label, send }: { ctx: Ctx; label: string; send: (title: string, body: TargetStateRequest) => void }) {
  return (
    <>
      <button class="btn sm" disabled={ctx.readOnly} aria-label={`Step ${label} down`} title="One step down"
        onClick={() => send('step down', { dim: 'step_down' })}>
        −
      </button>
      <button class="btn sm" disabled={ctx.readOnly} aria-label={`Step ${label} up`} title="One step up"
        onClick={() => send('step up', { dim: 'step_up' })}>
        +
      </button>
      <BlindLevel label={label} off={ctx.readOnly} onLevel={(level) => send(`level ${level}`, levelBody(level))} />
    </>
  )
}

function ChannelControls({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const label = recordLabel('channel', rec.number)
  const send = (title: string, body: TargetStateRequest) =>
    ctx.command(rec, `${label} ${title}`, () => api.clusterChannelTarget(rec.number, body))
  return (
    <span class="btns">
      <button class="btn sm" disabled={ctx.readOnly} onClick={() => send('on', { power: 'on' })}>
        On
      </button>
      <button class="btn sm" disabled={ctx.readOnly} onClick={() => send('off', { power: 'off' })}>
        Off
      </button>
      {hasLamps(rec) && <DimControls ctx={ctx} label={label} send={send} />}
    </span>
  )
}

function Controls({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const label = recordLabel(ctx.kind, rec.number)
  return (
    <td class="acts-col" onClick={(e) => e.stopPropagation()}>
      {ctx.kind === 'channel' ? (
        <ChannelControls ctx={ctx} rec={rec} />
      ) : (
        <button
          class="btn sm recall"
          disabled={ctx.readOnly}
          onClick={() => ctx.command(rec, `${label} recall`, () => api.recallClusterScene(rec.number))}
        >
          Recall
        </button>
      )}
    </td>
  )
}

function NameChips({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const edits = editsOf(ctx.draft, recordKey(ctx.kind, rec))
  const ignores = ignoresChip(ignoringNodes(rec.number, ctx.world.all[ctx.kind], ctx.me))
  return (
    <>
      {!hasLamps(rec) && <Chip cls="muted">switch, no lamps</Chip>}
      {edits > 0 && <Chip cls="warn">{edits === 1 ? '1 edit' : `${edits} edits`}</Chip>}
      {rec.source === 'stale' && <Chip cls="muted">home node {rec.home_node} silent</Chip>}
      {rec.source === 'copy' && <Chip cls="muted">home node {rec.home_node} not heard</Chip>}
      {ignores && <Chip cls="muted">{ignores}</Chip>}
    </>
  )
}

function StateCell({ ctx, rec }: { ctx: Ctx; rec: ClusterRecordItem }) {
  const gaps = () => channelGaps(rec, ctx.world.all.channel, ctx.status, ctx.world.unread.channel.length > 0 || ctx.world.infoUnread)
  const view = hasLamps(rec) ? channelState(rec.state, gaps(), rec.source) : switchState(rec.state)
  return (
    <td class="state-col">
      <StateMark view={view} />
    </td>
  )
}

const DETAIL_COLUMNS: Record<Kind, number> = { channel: 5, scene: 4 }

function span(kind: Kind): number {
  return DETAIL_COLUMNS[kind]
}

function RecordRow({ ctx, rec }: { ctx: Ctx; rec: ClusterRecordItem }) {
  const label = recordLabel(ctx.kind, rec.number)
  const open = ctx.isOpen(rec.number)
  return (
    <tr class={open ? 'exprow open' : 'exprow'} onClick={() => ctx.toggle(rec.number)}>
      <td class="num">
        <button
          class="chev"
          aria-expanded={open}
          aria-label={`${open ? 'Close' : 'Open'} ${label}`}
          onClick={(e) => {
            e.stopPropagation()
            ctx.toggle(rec.number)
          }}
        />
        {label}
      </td>
      <td class="nm-col">
        <span class="nm">{rec.name}</span>
        <NameChips ctx={ctx} rec={rec} />
      </td>
      <td class="unit">{homeCell(rec)}</td>
      <NodesCell ctx={ctx} rec={rec} />
      {ctx.kind === 'channel' && <StateCell ctx={ctx} rec={rec} />}
      <Controls ctx={ctx} rec={rec} />
    </tr>
  )
}

function RowError({ err, kind }: { err: RowErr | undefined; kind: Kind }) {
  if (!err) return null
  return (
    <tr class="rowerr">
      <td />
      <td colSpan={span(kind)} role="alert">
        Not sent: {err.text}
        {err.settings && (
          <>
            {' '}
            <a href={SETTINGS_HREF}>Cluster settings</a>
          </>
        )}
      </td>
    </tr>
  )
}

function relayOf(answer: unknown): Accepted | null {
  const a = answer as Partial<Accepted> | null
  return a && a.type === 'cluster_relay' && typeof a.operation_id === 'string' ? { operation_id: a.operation_id, type: a.type } : null
}

function deleteRecord(ctx: Ctx, rec: ClusterRecord) {
  const key = recordKey(ctx.kind, rec)
  const label = recordLabel(ctx.kind, rec.number)
  ctx.setErr(key, 'name', '')
  api
    .deleteClusterRecord(ctx.kind, rec.number, rec.revision)
    .then(async (answer) => {
      const relay = relayOf(answer)
      if (relay) {
        notify(`Delete ${label}`, 'info', `Sent to node ${rec.home_node}, its home`)
        const op = await awaitOperation({ ...relay, status: 'accepted' })
        notify(`Delete ${label}`, op.status === 'succeeded' ? 'succeeded' : 'failed', relayWords(rec.home_node, op))
      } else notify(`Delete ${label}`, 'succeeded', 'Deleted')
      ctx.edit((d) => dropRecord(d, key), key)
      ctx.reload()
    })
    .catch((e) => {
      ctx.setErr(key, 'name', refusalFrom(e, 'records').text)
      if (e instanceof ApiError && e.status === 404) ctx.reload()
    })
}

function relayWords(node: number, op: Operation): string {
  const r = op.result
  if (r?.outcome === 'applied') return `Applied on node ${node}.`
  if (r?.outcome === 'refused') return `Node ${node} refused: ${refusalOf(r.status, r.error ?? '', r.message ?? '', 'records').text}`
  if (r?.outcome === 'unreachable') return unreachableText(node, r.cause)
  if (r?.outcome === 'not_applied') return notAppliedText(node)
  return unknownText(node)
}

function NameField({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const key = recordKey(ctx.kind, rec)
  const err = ctx.errs[key]?.name?.text
  const dirty = key in ctx.draft.names
  return (
    <input
      class={dirty ? 'txt dirty' : 'txt'}
      aria-invalid={err !== undefined}
      value={nameShown(ctx.draft, ctx.kind, rec)}
      aria-label={`Name of ${recordLabel(ctx.kind, rec.number)}`}
      disabled={ctx.readOnly || ctx.busy}
      onInput={(e) => {
        const raw = e.currentTarget.value
        ctx.edit((d) => editName(d, ctx.kind, rec, raw), key)
      }}
    />
  )
}

function DeleteButton({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const tapKey = deleteKey(ctx.kind, rec)
  const sure = ctx.armed === tapKey
  return (
    <button
      class={sure ? 'btn sm sure' : 'btn sm'}
      disabled={ctx.readOnly || ctx.busy}
      onClick={() => ctx.tap(tapKey, () => deleteRecord(ctx, rec))}
    >
      {sure ? 'Sure?' : 'Delete'}
    </button>
  )
}

function NameRow({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const home = homeName(ctx.kind, rec)
  const key = recordKey(ctx.kind, rec)
  const err = ctx.errs[key]?.name?.text
  const target = ctx.kind === 'channel' ? { kind: 'channel' as const, number: rec.number } : { kind: 'scene' as const, number: rec.number }
  return (
    <>
      <div class="mrow">
        <span class="mnode">Name</span>
        {home.editable ? <NameField ctx={ctx} rec={rec} /> : <span class="nm">{rec.name}</span>}
        <span class="unit">{home.text}</span>
        <span class="mgrow" />
        <RuleButton target={target} name={rec.name} />
        {home.editable && <DeleteButton ctx={ctx} rec={rec} />}
        {home.openNode !== null && (
          <OpenNode node={statusNode(ctx, home.openNode)} label={`Open node ${home.openNode}`} />
        )}
        {err && <span class="fielderr">{err}</span>}
      </div>
      <OutcomeLines ctx={ctx} keyOf={key} whats={['name']} />
    </>
  )
}

function useRecordParts(ctx: Ctx, rec: ClusterRecord): ClusterNodePart[] {
  const fallback = ctx.world.all[ctx.kind].filter(
    (p) => p.record.number === rec.number && sameMark(p.record.birth_mark, rec.birth_mark),
  )
  const [parts, setParts] = useState<ClusterNodePart[] | null>(null)
  const { kind, world } = ctx
  useEffect(() => {
    let live = true
    api
      .clusterRecord(kind, rec.number)
      .then((d) => {
        if (live) setParts(sameMark(d.birth_mark, rec.birth_mark) ? d.parts : null)
      })
      .catch(() => {
        if (live) setParts(null)
      })
    return () => {
      live = false
    }
  }, [kind, rec.number, rec.birth_mark.generation, rec.birth_mark.nonce, world])
  return parts ?? fallback
}

function detailNodes(ctx: Ctx, parts: ClusterNodePart[]): number[] {
  const nodes = new Set([ctx.me, ...parts.map((p) => p.node), ...(ctx.status?.nodes ?? []).map((n) => n.node), ...ctx.world.unread[ctx.kind]])
  return [...nodes].sort((a, b) => (a === ctx.me ? -1 : b === ctx.me ? 1 : a - b))
}

function RecordDetail({ ctx, rec }: { ctx: Ctx; rec: ClusterRecord }) {
  const parts = useRecordParts(ctx, rec).filter((p) => p.link !== 'orphan')
  const nodes = hasLamps(rec) ? detailNodes(ctx, parts) : []
  useEffect(() => {
    if (ctx.kind === 'channel' && nodes.length > 0) ctx.want(nodes)
  }, [nodes.join(',')])
  return (
    <tr class="expdetail">
      <td />
      <td colSpan={span(ctx.kind)}>
        <div class="members">
          <NameRow ctx={ctx} rec={rec} />
          {!hasLamps(rec) && <SwitchNote />}
          {nodes.map((node) => (
            <NodePart key={node} ctx={ctx} rec={rec} node={node} part={nodePartOf(rec, parts, node) ?? (node === ctx.me ? nodePartOf(rec, ctx.world.own[ctx.kind], node) : null)} />
          ))}
        </div>
      </td>
    </tr>
  )
}

function SwitchNote() {
  return (
    <div class="mrow">
      <span class="unit">
        Keys of any controller share it: a key joins it on the Keys tab of its button, under «Its own on / off». It is off
        after all controllers restart together.
      </span>
    </div>
  )
}

function OrphanRow({ ctx, part }: { ctx: Ctx; part: ClusterNodePart }) {
  const local = localOf(part)
  const key = finishKey(ctx.kind, part)
  const sure = ctx.armed === key
  const face = strayFace(part)
  return (
    <tr>
      <td class="num">{recordLabel(ctx.kind, part.record.number)}</td>
      <td class="nm-col">
        <span class="nm name-faint">{orphanName(ctx.kind, part, ctx.world.records[ctx.kind])}</span>
        <Chip cls="muted">{face.chip}</Chip>
      </td>
      <td class="unit">this node</td>
      <td class="nodes">{localLabel(ctx.kind, local, part.adapter)} of this node</td>
      {ctx.kind === 'channel' && <td class="state-col" />}
      <td class="acts-col">
        <button
          class={sure ? 'btn sm sure' : 'btn sm'}
          disabled={ctx.readOnly || ctx.busy}
          onClick={() => ctx.tap(key, () => ctx.removePart(null, ctx.me, part))}
        >
          {sure ? 'Sure?' : face.act}
        </button>
      </td>
    </tr>
  )
}

function RecordTable({ ctx }: { ctx: Ctx }) {
  const records = ctx.world.records[ctx.kind]
  const orphans = orphansOf(ctx.world.own[ctx.kind], ctx.world.records[ctx.kind])
  const scene = ctx.kind === 'scene'
  return (
    <div class="table-wrap">
      <table class="ctable">
        <thead>
          <tr>
            <th>{scene ? 'Scene' : 'Channel'}</th>
            <th>Name</th>
            <th>Home</th>
            <th>{scene ? 'Recalls on' : 'Nodes'}</th>
            {!scene && <th>State</th>}
            <th class="acts-col">{scene ? '' : 'Control'}</th>
          </tr>
        </thead>
        <tbody>
          {records.map((rec) => (
            <RecordRows key={recordKey(ctx.kind, rec)} ctx={ctx} rec={rec} />
          ))}
          {orphans.map((p) => (
            <OrphanRow key={`${p.adapter}:${localOf(p)}`} ctx={ctx} part={p} />
          ))}
        </tbody>
      </table>
    </div>
  )
}

function RecordRows({ ctx, rec }: { ctx: Ctx; rec: ClusterRecordItem }) {
  return (
    <>
      <RecordRow ctx={ctx} rec={rec} />
      <RowError err={ctx.rowErr[`${ctx.kind}:${rec.number}`]} kind={ctx.kind} />
      {ctx.isOpen(rec.number) && <RecordDetail ctx={ctx} rec={rec} />}
    </>
  )
}

interface NumberErr {
  text: string
  node: number | null
}

interface Relayed {
  text: string
  verdict: 'ok' | 'warn' | 'err' | 'plain'
  chip: string
}

function relayedOf(node: number, label: string, op: Operation): Relayed {
  const r = op.result
  if (r?.outcome === 'applied') return { text: `${label}: sent to node ${node}, its home. The row appears when node ${node} announces it.`, verdict: 'ok', chip: 'applied' }
  if (r?.outcome === 'refused' || r?.outcome === 'unreachable' || r?.outcome === 'not_applied')
    return { text: relayWords(node, op), verdict: 'err', chip: r.outcome.replace('_', ' ') }
  return { text: `${label}: ${unknownText(node)} The row appears when node ${node} announces it.`, verdict: 'plain', chip: 'unknown' }
}

function useCreate(ctx: Ctx, onClose: () => void) {
  const [err, setErr] = useState<NumberErr | null>(null)
  const [busy, setBusy] = useState(false)
  const [relayed, setRelayed] = useState<Relayed | null>(null)
  const { kind, me } = ctx
  const create = async (num: string, name: string, holds: ClusterChannelKind) => {
    const read = parseRecordNumber(kind, num, me, (n) => silentNode(ctx, n))
    if (!read.ok) return setErr({ text: read.text, node: read.node })
    setBusy(true)
    setRelayed(null)
    try {
      const body = { ...(read.number === null ? {} : { number: read.number }), ...(name.trim() ? { name: name.trim() } : {}), ...(holds === 'switch' ? { kind: holds } : {}) }
      const answer = await retryNonce(() => api.createClusterRecord(kind, body))
      const relay = relayOf(answer)
      const label = recordLabel(kind, read.number ?? 0)
      if (relay) {
        setRelayed({ text: `${label}: sent to node ${read.home}; waiting for its answer.`, verdict: 'plain', chip: 'in progress' })
        const nonce = (answer as { nonce?: number }).nonce
        if (nonce !== undefined && read.number !== null) ctx.expect(read.number, nonce)
        setRelayed(relayedOf(read.home, label, await awaitOperation({ ...relay, status: 'accepted' })))
        ctx.reload()
        return
      }
      const rec = answer as ClusterRecord
      notify(`${NEW_LABEL[kind]}`, 'succeeded', `Created ${recordLabel(kind, rec.number)}`)
      ctx.openRow(rec.number)
      ctx.reload()
      onClose()
    } catch (e) {
      setErr({ text: refusalFrom(e, 'records').text, node: null })
    } finally {
      setBusy(false)
    }
  }
  return { err, setErr, busy, relayed, create }
}

function NewRecord({ ctx, onClose }: { ctx: Ctx; onClose: () => void }) {
  const [name, setName] = useState('')
  const [num, setNum] = useState('')
  const [holds, setHolds] = useState<ClusterChannelKind>('lamps')
  const c = useCreate(ctx, onClose)
  const read = parseRecordNumber(ctx.kind, num, ctx.me)
  const elsewhere = read.ok && read.number !== null ? elsewhereText(ctx.kind, read.number, ctx.me) : null
  return (
    <>
      <NewRecordStrip kind={ctx.kind} me={ctx.me} name={name} num={num} holds={holds} setHolds={setHolds} err={c.err} busy={c.busy} ctx={ctx} elsewhere={elsewhere}
        setName={setName} setNum={(v) => { setNum(v); c.setErr(null) }} create={() => void c.create(num, name, holds)} onClose={onClose} />
      {c.relayed && (
        <div class="newrec">
          <span class="mout">{c.relayed.text}</span>
          <span class={c.relayed.verdict === 'plain' ? 'verdict' : `verdict ${c.relayed.verdict}`}>{c.relayed.chip}</span>
        </div>
      )}
    </>
  )
}

const HOLDS: readonly Choice<ClusterChannelKind>[] = [
  ['lamps', 'Lamps'],
  ['switch', 'No lamps, only on / off'],
]

const PRESETS: readonly Choice<Preset>[] = [
  ['own', 'Own channels'],
  ['same', 'Same numbers'],
]

function NewRecordStrip(p: {
  ctx: Ctx
  kind: Kind
  me: number
  name: string
  num: string
  holds: ClusterChannelKind
  setHolds: (v: ClusterChannelKind) => void
  err: NumberErr | null
  busy: boolean
  elsewhere: string | null
  setName: (v: string) => void
  setNum: (v: string) => void
  create: () => void
  onClose: () => void
}) {
  const noun = p.kind === 'channel' ? 'channel' : 'scene'
  const node = p.err?.node ?? null
  return (
    <div class="newrec">
      <input class="txt" placeholder={`Name — ${p.kind === 'channel' ? 'Channel' : 'Scene'} N when empty`}
        aria-label={`Name of the new ${noun}`} value={p.name} onInput={(e) => p.setName(e.currentTarget.value)} />
      <input class="num" aria-invalid={p.err !== null && p.err !== undefined} placeholder="next" aria-label={`Number of the new ${noun}`}
        value={p.num} onInput={(e) => p.setNum(e.currentTarget.value)} />
      {p.kind === 'channel' && <Chips label="The new channel holds" choices={HOLDS} on={p.holds} pick={p.setHolds} />}
      <span class="unit">{p.elsewhere ?? blockText(p.kind, p.me)}</span>
      <span class="mgrow" />
      <button class="btn sm primary" disabled={p.busy} onClick={p.create}>Create</button>
      <button class="btn sm ghost" onClick={p.onClose}>Close</button>
      {p.err && (
        <span class="fielderr">
          {p.err.text}{' '}
          {node !== null && statusNode(p.ctx, node) && (
            <a href={nodeHref(statusNode(p.ctx, node) as ClusterNode)} target="_blank" rel="noopener noreferrer">
              Open node {node}
            </a>
          )}
        </span>
      )}
    </div>
  )
}

const OUTCOME_CHIP: Record<PresetOutcome['state'], [string, string]> = {
  done: ['ok', 'done'],
  skipped: ['muted', 'skipped'],
  refused: ['err', 'refused'],
}

function PlanLine({ row, ticked, outcome, disabled, onTick }: {
  row: PlanRow
  ticked: boolean
  outcome: PresetOutcome | undefined
  disabled: boolean
  onTick: () => void
}) {
  const chip = outcome ? OUTCOME_CHIP[outcome.state] : null
  return (
    <div class="planrow">
      <input type="checkbox" checked={ticked} disabled={disabled || row.action === 'skip'} aria-label={row.label} onChange={onTick} />
      <span class="mono">{row.label}</span>
      <span class="what">{outcome && outcome.state !== 'skipped' ? outcome.text : row.text}</span>
      {chip ? <Chip cls={chip[0]}>{chip[1]}</Chip> : <span />}
    </div>
  )
}

interface PresetRun {
  rows: PlanRow[]
  outcomes: PresetOutcome[]
}

function usePresetRun(ctx: Ctx) {
  const [run, setRun] = useState<PresetRun | null>(null)
  const [busy, setBusy] = useState(false)
  const start = async (rows: PlanRow[], ticked: (r: PlanRow) => boolean) => {
    setBusy(true)
    const chosen = rows.filter(ticked)
    const outcomes = await runPreset(ctx.kind, chosen, ctx.world.records[ctx.kind], {
      create: (kind, number, name) => api.createClusterRecord(kind, { number, ...(name ? { name } : {}) }) as Promise<ClusterRecord>,
      link: (kind, local, body) => api.putClusterPart(kind, ADAPTER, local, body),
      refusal: (e) => refusalFrom(e, 'records').text,
    })
    setRun({ rows, outcomes })
    setBusy(false)
    ctx.reload()
  }
  return { run, setRun, busy, start }
}

function Presets({ ctx, onClose }: { ctx: Ctx; onClose: () => void }) {
  const { kind, world, me } = ctx
  const [preset, setPreset] = useState<Preset>(kind === 'channel' ? 'own' : 'same')
  const [unticked, setUnticked] = useState<Set<number>>(new Set())
  const { run, setRun, busy, start } = usePresetRun(ctx)
  const live = presetPlan(kind, preset, offeredLocals(world.locals[kind]), world.records[kind], world.own[kind], me)
  const rows = run?.rows ?? live
  const ticked = (r: PlanRow) => !unticked.has(r.local)
  const todo = rows.filter((r) => r.action !== 'skip' && ticked(r)).length
  const pick = (next: Preset) => {
    setPreset(next)
    setRun(null)
  }
  const tick = (local: number) => {
    const next = new Set(unticked)
    if (!next.delete(local)) next.add(local)
    setUnticked(next)
  }
  return (
    <>
      <div class="newrec">
        <Chips label="Where the groups go" choices={kind === 'channel' ? PRESETS : PRESETS.slice(1)} on={preset} pick={pick} />
        <span class="unit">{presetUnit(kind, preset, me)}</span>
      </div>
      <PlanBody rows={rows} run={run} busy={busy} ticked={ticked} tick={tick} todo={todo} kind={kind}
        onDo={() => void start(live, ticked)} onClose={onClose} />
    </>
  )
}

function PlanActions({ run, busy, todo, onDo, onClose }: {
  run: PresetRun | null
  busy: boolean
  todo: number
  onDo: () => void
  onClose: () => void
}) {
  return (
    <div class="planrow">
      <span />
      <span />
      <span class="mgrow" />
      <span class="btns">
        {!run && (
          <button class="btn sm primary" disabled={busy || todo === 0} onClick={onDo}>
            Do {todo}
          </button>
        )}
        <button class="btn sm ghost" onClick={onClose}>
          Close
        </button>
      </span>
    </div>
  )
}

function PlanBody(p: {
  kind: Kind
  rows: PlanRow[]
  run: PresetRun | null
  busy: boolean
  ticked: (r: PlanRow) => boolean
  tick: (local: number) => void
  todo: number
  onDo: () => void
  onClose: () => void
}) {
  const outcomeOf = (r: PlanRow) => p.run?.outcomes.find((o) => o.local === r.local)
  return (
    <div class="plan">
      {p.rows.length === 0 && (
        <div class="planrow">
          <span />
          <span class="what">No {LOCAL_NOUN[p.kind]} of this node has a name or members.</span>
        </div>
      )}
      {p.rows.map((r) => (
        <PlanLine key={r.local} row={r} ticked={p.ticked(r)} outcome={outcomeOf(r)} disabled={p.busy || p.run !== null}
          onTick={() => p.tick(r.local)} />
      ))}
      <PlanActions run={p.run} busy={p.busy} todo={p.todo} onDo={p.onDo} onClose={p.onClose} />
    </div>
  )
}

type Strip = 'new' | 'preset' | null

function RecordsCard({ ctx }: { ctx: Ctx }) {
  const [strip, setStrip] = useState<Strip>(null)
  useEffect(() => setStrip(null), [ctx.kind])
  const toggle = (next: Strip) => setStrip(strip === next ? null : next)
  const presetLabel = ctx.kind === 'channel' ? "From this node's groups…" : 'Same numbers'
  const block = ctx.status?.own.block
  const off = ctx.readOnly || ctx.busy || blockHolds(block)
  const note = ctx.readOnly ? null : blockNote(ctx.status?.own, ctx.me)
  const empty = ctx.world.records[ctx.kind].length === 0 && orphansOf(ctx.world.own[ctx.kind], ctx.world.records[ctx.kind]).length === 0
  return (
    <div class="card">
      <header>
        <h3>{CARD_TITLE[ctx.kind]}</h3>
        <span class="btns">
          <button class={strip === 'new' ? 'btn sm primary' : 'btn sm'} disabled={off} onClick={() => toggle('new')}>
            {NEW_LABEL[ctx.kind]}
          </button>
          <button class={strip === 'preset' ? 'btn sm primary' : 'btn sm'} disabled={off} onClick={() => toggle('preset')}>
            {presetLabel}
          </button>
        </span>
      </header>
      {note && <p class="req">{note}</p>}
      {strip === 'new' && !off && <NewRecord ctx={ctx} onClose={() => setStrip(null)} />}
      {strip === 'preset' && !off && <Presets ctx={ctx} onClose={() => setStrip(null)} />}
      {empty ? <EmptyRecords kind={ctx.kind} /> : <RecordTable ctx={ctx} />}
    </div>
  )
}

function EmptyRecords({ kind }: { kind: Kind }) {
  if (kind === 'scene')
    return (
      <div class="empty">
        No cluster scene yet. <b>New scene</b> creates one on this node; <b>Same numbers</b> links this node's scenes
        to cluster scenes of the same number.
      </div>
    )
  return (
    <div class="empty">
      No channel in the cluster yet. <b>New channel</b> creates one on this node; <b>From this node's groups…</b> makes
      channels of this node's groups.
    </div>
  )
}

function ApplyBar({ draft, busy, onDiscard, onApply }: {
  draft: Draft
  busy: boolean
  onDiscard: () => void
  onApply: () => void
}) {
  const items = draftItems(draft)
  if (items.length === 0) return null
  return (
    <div class="footer-bar">
      <span class="n">{draftLine(items)}</span>
      <span class="spacer" />
      <button class="btn ghost" disabled={busy} onClick={onDiscard}>
        Discard
      </button>
      <button class="btn primary" disabled={busy} onClick={onApply}>
        Apply
      </button>
    </div>
  )
}

function Head({ world, status }: { world: World | null; status: ClusterStatus | null }) {
  const line = nodeLine(status)
  const on = world?.settings.enabled
  const sub = !world ? null : on && line ? `${world.settings.cluster_name} · ${line.text}` : on ? world.settings.cluster_name : 'cluster off'
  return (
    <div class="head">
      <h1>Cluster</h1>
      {sub && <span class="sub">{sub}</span>}
    </div>
  )
}

type View = Kind | 'lamps' | 'inputs'

function Tabs({ view, world }: { view: View; world: World }) {
  return (
    <>
      <div class="ptabs">
        {(['channel', 'scene'] as const).map((k) => (
          <a key={k} class={k === view ? 'ptab active' : 'ptab'} href={TAB_HREF[k]}>
            {TAB_TITLE[k]}
            <span class="hint">{world.records[k].length}</span>
          </a>
        ))}
        <a class={view === 'lamps' ? 'ptab active' : 'ptab'} href={LAMPS_HREF}>
          Lamps
        </a>
        <a class={view === 'inputs' ? 'ptab active' : 'ptab'} href={INPUTS_HREF}>
          Inputs
        </a>
      </div>
      <div class="ptabline" />
    </>
  )
}

function OffEmpty() {
  return (
    <div class="card">
      <div class="empty">
        This controller is not part of a cluster. Channels, scenes and lamps of the cluster appear here once the cluster
        is on.
        <br />
        <br />
        <a class="btn sm" href={SETTINGS_HREF}>
          Cluster settings
        </a>
      </div>
    </div>
  )
}

function Banners({ world, peerUrl }: { world: World; peerUrl: string | null }) {
  return (
    <>
      {world.settings.read_only && (
        <StandbyBanner peerUrl={peerUrl}>
          This board is the standby of its pair: channels, scenes and lamps are shown here, not switched or edited.
        </StandbyBanner>
      )}
      {!world.settings.enabled && (
        <p class="req">
          The cluster is off. Channels and scenes recorded on this node can still be edited; On, Off and Recall are
          refused until it is turned on in <a href={SETTINGS_HREF}>Cluster settings</a>.
        </p>
      )}
    </>
  )
}

function hasAnything(world: World): boolean {
  return (['channel', 'scene'] as const).some((k) => world.records[k].length + world.own[k].length > 0)
}

function useOpened(kind: Kind, open: string | undefined) {
  const [opened, setOpened] = useState<Set<string>>(() => new Set(open ? [`${kind}:${open}`] : []))
  useEffect(() => {
    if (open) setOpened((now) => new Set(now).add(`${kind}:${open}`))
  }, [kind, open])
  const flip = (n: number) =>
    setOpened((now) => {
      const next = new Set(now)
      const key = `${kind}:${n}`
      if (!next.delete(key)) next.add(key)
      return next
    })
  const add = (n: number) => setOpened((now) => new Set(now).add(`${kind}:${n}`))
  const addMany = (numbers: Record<Kind, number[]>) =>
    setOpened((now) => {
      const next = new Set(now)
      for (const k of ['channel', 'scene'] as const) numbers[k].forEach((n) => next.add(`${k}:${n}`))
      return next
    })
  return { isOpen: (n: number) => opened.has(`${kind}:${n}`), toggle: flip, openRow: add, addMany }
}

function useExpected(world: World | null, kind: Kind, openRow: (n: number) => void) {
  const [expected, setExpected] = useState<{ kind: Kind; number: number; nonce: number }[]>([])
  useEffect(() => {
    if (!world || expected.length === 0) return
    const seen = expected.filter((x) => world.records[x.kind].some((r) => r.number === x.number && r.birth_mark.nonce === x.nonce))
    if (seen.length === 0) return
    seen.filter((x) => x.kind === kind).forEach((x) => openRow(x.number))
    setExpected((now) => now.filter((x) => !seen.includes(x)))
  }, [world])
  return (number: number, nonce: number) => setExpected((now) => [...now, { kind, number, nonce }])
}

function useCommands(reload: () => void) {
  const [rowErr, setRowErr] = useState<Record<string, RowErr>>({})
  const command = (kind: Kind, rec: ClusterRecord, title: string, send: () => Promise<unknown>) => {
    const key = `${kind}:${rec.number}`
    setRowErr((now) => without(now, key))
    send()
      .then(() => notify(title, 'succeeded', 'Sent'))
      .catch((e) => {
        setRowErr((now) => ({ ...now, [key]: rowErrOf(e) }))
        if (e instanceof ApiError && e.status === 404) reload()
      })
  }
  return { rowErr, command }
}

const OWN_ACCEPTED = 'accepted' as const

function follow(accepted: Accepted, onUpdate: (op: Operation) => void): Promise<Operation> {
  return awaitOperation({ ...accepted, status: OWN_ACCEPTED }, onUpdate)
}

const APPLY_BASE = {
  rename: (kind: Kind, number: number, name: string, revision: number) => api.renameClusterRecord(kind, number, name, revision),
  unlink: (kind: Kind, node: number, local: number) => api.deleteNodePart(kind, node, ADAPTER, local),
  link: (kind: Kind, node: number, local: number, body: ClusterPartWrite) => api.putNodePart(kind, node, ADAPTER, local, body),
  lamps: (node: number, channels: ClusterLampsChannel[]) => api.putChannelLamps(node, { channels }),
  follow,
  refusal: (e: unknown) => refusalFrom(e, 'records').text,
  sleep: (ms: number) => new Promise<void>((r) => setTimeout(r, ms)),
}

function useNodeAux(world: World | null) {
  const [aux, setAux] = useState<Record<number, NodeAux>>({})
  const wanted = useRef<Set<number>>(new Set())
  const gates = useRef<Map<number, LatestRequestGate>>(new Map())
  const read = (node: number) => {
    const gate = gates.current.get(node) ?? createLatestRequestGate()
    gates.current.set(node, gate)
    const both = () => Promise.all([api.clusterGroupMap(node).catch(() => null), api.clusterNodeLamps(node).then((l) => l.lamps).catch(() => null)])
    void runLatestRequest(gate, both, ([map, lamps]) => setAux((now) => ({ ...now, [node]: { map, lamps } })), () => undefined)
  }
  useEffect(() => {
    wanted.current.forEach(read)
  }, [world])
  const want = (nodes: number[]) => {
    for (const n of nodes) {
      if (wanted.current.has(n)) continue
      wanted.current.add(n)
      read(n)
    }
  }
  const get = (node: number): NodeAux => aux[node] ?? { map: null, lamps: null }
  const names = (node: number, id: number) => {
    const lamp = aux[node]?.lamps?.find((l) => l.cluster_address.lamp === id && l.cluster_address.adapter === ADAPTER)
    return `${lampAddress(node, ADAPTER, id)}${lamp?.name ? ` ${lamp.name}` : ''}`
  }
  return { get, want, names }
}

function without<T>(map: Record<string, T>, key: string): Record<string, T> {
  const next = { ...map }
  delete next[key]
  return next
}

function errsOf(outcomes: Outcome[]): Errs {
  return fieldErrors(outcomes)
}

function useRecordDraft(world: World | null, reload: () => void, names: (node: number, id: number) => string, onTouched: (numbers: Record<Kind, number[]>) => void) {
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT)
  const [errs, setErrs] = useState<Errs>({})
  const [outcomes, setOutcomes] = useState<Outcome[]>([])
  const [progress, setProgress] = useState<Record<string, string>>({})
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    if (world) setDraft((now) => draftOnRead(now, world, world.settings.read_only))
  }, [world])
  const edit = (fn: (d: Draft) => Draft, key: string) => {
    setDraft(fn)
    setErrs((now) => without(now, key))
  }
  const setErr = (key: string, what: What, text: string) =>
    setErrs((now) => ({ ...now, [key]: { ...now[key], [what]: text ? { text, remedy: null } : undefined } }))
  const ports = { ...APPLY_BASE, progress: (key: string, text: string) => setProgress((now) => ({ ...now, [key]: text })) }
  const apply = async () => {
    if (!world) return
    setBusy(true)
    setOutcomes([])
    setProgress({})
    onTouched(touched(draft))
    const out = await runApply(planApply(draft, world.records, world.all, world.settings.node_number), ports, names)
    setOutcomes(out)
    setErrs(errsOf(out))
    setDraft((now) => draftAfter(now, out))
    setBusy(false)
    reload()
  }
  const run = async (key: string, item: string, act: () => Promise<Outcome[]>, settled?: (out: Outcome[]) => void) => {
    setBusy(true)
    setProgress({ [key]: `${item}: in progress` })
    const out = await act()
    setOutcomes((now) => [...now.filter((o) => o.key !== key), ...out])
    setErrs((now) => ({ ...Object.fromEntries(Object.entries(now).filter(([k]) => k !== key)), ...errsOf(out) }))
    settled?.(out)
    setBusy(false)
    reload()
  }
  const discard = () => {
    setDraft(EMPTY_DRAFT)
    setErrs({})
    setOutcomes([])
  }
  const [, leaveBar] = useLeaveGuard(draftItems(draft).length > 0 ? 'A change to the cluster' : null, discard, staysOn('cluster'))
  return { draft, edit, errs, setErr, outcomes, progress, busy, apply, run, discard, ports, leaveBar }
}

function touched(draft: Draft): Record<Kind, number[]> {
  const out: Record<Kind, number[]> = { channel: [], scene: [] }
  for (const key of [...Object.keys(draft.names), ...Object.keys(draft.parts), ...Object.keys(draft.lamps)]) {
    out[keyRecord(key).startsWith('scene:') ? 'scene' : 'channel'].push(keyNumber(key))
  }
  return out
}

function Page({ children }: { children: ComponentChildren }) {
  return <div>{children}</div>
}

const SCENES_HINT =
  "A cluster scene recalls, on each node, the scene chosen for it there. What a scene sets is edited in that node's scene editor."

function Loaded(p: { ctx: Ctx; view: View; rd: ReturnType<typeof useRecordDraft>; peerUrl: string | null }) {
  const { ctx, rd, view } = p
  const settings = ctx.world.settings
  return (
    <Page>
      <Head world={ctx.world} status={ctx.status} />
      <Banners world={ctx.world} peerUrl={p.peerUrl} />
      <Tabs view={view} world={ctx.world} />
      {view === 'scene' && <p class="hint">{SCENES_HINT}</p>}
      {view === 'inputs' && <ClusterInputsTab me={ctx.me} share={settings.share_input_events} status={ctx.status} />}
      {view === 'lamps' && (
        <ClusterLampsTab me={ctx.me} on={settings.enabled} readOnly={ctx.readOnly} status={ctx.status}
          channels={ctx.world.records.channel.filter(hasLamps)} addToChannel={ctx.readOnly ? null : (n, lamps) => addLamps(ctx, n, lamps)} />
      )}
      {(view === 'channel' || view === 'scene') && <RecordsCard ctx={ctx} />}
      {rd.leaveBar}
      {!ctx.readOnly && view !== 'lamps' && !rd.leaveBar && (
        <ApplyBar draft={rd.draft} busy={rd.busy} onDiscard={rd.discard} onApply={() => void rd.apply()} />
      )}
    </Page>
  )
}

function addLamps(ctx: Ctx, number: number, lamps: ClusterLamp[]): { added: string[]; skipped: string[] } {
  const rec = ctx.world.records.channel.find((r) => r.number === number)
  if (!rec) return { added: [], skipped: [`CH${number} is gone`] }
  if (ctx.busy) return { added: [], skipped: ['an Apply is running; add the lamps when it ends'] }
  const how = { rec, parts: ctx.world.all.channel, silent: (n: number) => silentNode(ctx, n) }
  const plan = addToChannel(ctx.draft, lamps, how)
  if (plan.added.length > 0) {
    ctx.edit((d) => addToChannel(d, lamps, how).draft, recordKey('channel', rec))
    ctx.openRow(number)
    if (plan.skipped.length > 0) notify('Add to channel', 'info', `Left out: ${plan.skipped.join('; ')}`)
  }
  return { added: plan.added, skipped: plan.skipped }
}

function Waiting({ world, status, error }: { world: World | null; status: ClusterStatus | null; error: string | null }) {
  return (
    <Page>
      <Head world={world} status={status} />
      {world ? (
        <OffEmpty />
      ) : (
        <div class="empty">{error ? `Cluster records cannot be read: ${error}` : 'Loading the cluster…'}</div>
      )}
    </Page>
  )
}

async function readTimed<T>(read: () => Promise<T>): Promise<Timed<T> | null> {
  const at = Date.now()
  try {
    return { at, value: await read() }
  } catch {
    return null
  }
}

interface ChannelStateRead {
  channels: Timed<ClusterRecordItem[]> | null
  parts: Record<number, Timed<ClusterNodePart[]>>
}

async function readChannelState(world: World, nodes: number[]): Promise<ChannelStateRead> {
  const holders = new Set(partNodes(world.info, 'channel', world.settings.node_number))
  const wanted = nodes.filter((n) => holders.has(n))
  const [channels, parts] = await Promise.all([
    readTimed(() => api.clusterRecords('channel')),
    Promise.all(wanted.map((n) => readTimed(() => api.clusterNodeParts('channel', n)))),
  ])
  const byNode: Record<number, Timed<ClusterNodePart[]>> = {}
  wanted.forEach((n, i) => {
    const got = parts[i]
    if (got) byNode[n] = got
  })
  return { channels, parts: byNode }
}

function useChannelState(world: World | null, view: View, reload: () => void) {
  const [refresh, setRefresh] = useState<StateRefresh>(NO_REFRESH)
  const frame = useRef<ClusterLampsNode[] | null>(null)
  const live = useRef({ world, view })
  live.current = { world, view }
  const entered = useRef(view)
  useEffect(() => {
    if (view === 'channel' && entered.current !== 'channel') reload()
    entered.current = view
  }, [view])
  const onEvent = (event: WsEvent): boolean => {
    if (event.type !== 'ClusterLamps' || !event.payload) return statusOnly(event)
    const after = (event.payload as ClusterLamps).nodes
    const moved = movedLampNodes(frame.current, after)
    frame.current = after
    const now = live.current
    if (!now.world || now.view !== 'channel') return true
    void readChannelState(now.world, moved).then((got) => setRefresh((r) => addRefresh(r, got.channels, got.parts)))
    return true
  }
  const merged = useMemo(() => (world ? withRefresh(world, refresh, world.settings.node_number) : null), [world, refresh])
  return { merged, onEvent }
}

function useImmediate(rd: ReturnType<typeof useRecordDraft>, world: World | null, kind: Kind, names: (node: number, id: number) => string) {
  const removePart = (rec: ClusterRecord | null, node: number, part: ClusterNodePart) => {
    const local = localOf(part)
    const label = localLabel(kind, local, part.adapter)
    const me = world?.settings.node_number ?? node
    if (!rec) {
      const title = `${strayFace(part).act} of ${label}`
      const step = removeStep(kind, finishKey(kind, part), title, node, local)
      void runApply({ steps: [step], me }, rd.ports, names).then(([o]) => {
        notify(title, o && LANDED.has(o.verdict) ? 'succeeded' : o?.verdict === 'unknown' ? 'info' : 'failed', o?.text ?? '')
      })
      return
    }
    const key = partKey(kind, rec, node)
    const item = `${recordLabel(kind, rec.number)} part on node ${node}`
    const act = () => runRemove(removeStep(kind, key, item, node, local), part.taken, label, me, rd.ports, names)
    void rd.run(key, item, act, (out) => {
      if (removeMayHaveLanded(out)) rd.edit((d) => dropPart(d, key), key)
    })
  }
  const writeAgain = (rec: ClusterRecord, node: number, ids: number[]) => {
    const key = partKey('channel', rec, node)
    const item = `${recordLabel('channel', rec.number)} lamps on node ${node}`
    const channel = { number: rec.number, birth_mark: rec.birth_mark, virtual_lamps: ids }
    const entry = { key, item, channel, adds: false, removes: false, restore: null }
    void rd.run(key, item, () => runApply({ steps: [{ op: 'lamps', node, entries: [entry] }], me: world?.settings.node_number ?? node }, rd.ports, names))
  }
  return { removePart, writeAgain }
}

export function ClusterControl({ tab, open }: { tab?: string; open?: string }) {
  const kind: Kind = tab === 'scenes' ? 'scene' : 'channel'
  const view: View = tab === 'inputs' ? 'inputs' : tab === 'lamps' ? 'lamps' : kind
  const onEventRef = useRef<(event: WsEvent) => boolean>(statusOnly)
  const { data: read, error, reload } = useLive(readWorld, ['cluster'], { onEvent: (e) => onEventRef.current(e) })
  const state = useChannelState(read, view, () => void reload())
  onEventRef.current = state.onEvent
  const world = state.merged
  const status = useClusterStatus().read?.status ?? null
  const peerUrl = usePeerUrl(world?.settings.read_only ?? false)
  const rows = useOpened(kind, open)
  const expect = useExpected(world, kind, rows.openRow)
  const { rowErr, command } = useCommands(() => void reload())
  const aux = useNodeAux(world)
  const rd = useRecordDraft(world, () => void reload(), aux.names, rows.addMany)
  const now = useImmediate(rd, world, kind, aux.names)
  const [armed, tap] = useConfirmTap<string>()
  if (!world || (!world.settings.enabled && !hasAnything(world)))
    return <Waiting world={world} status={status} error={error} />
  const ctx: Ctx = {
    world, kind, me: world.settings.node_number, readOnly: world.settings.read_only, busy: rd.busy, status,
    draft: rd.draft, edit: rd.edit, errs: rd.errs, setErr: rd.setErr, outcomes: rd.outcomes, progress: rd.progress, rowErr,
    command: (rec, title, send) => command(kind, rec, title, send),
    armed, tap, reload: () => void reload(), isOpen: rows.isOpen, toggle: rows.toggle, openRow: rows.openRow,
    aux: aux.get, want: aux.want, names: aux.names, removePart: now.removePart, writeAgain: now.writeAgain, expect,
  }
  return <Loaded ctx={ctx} view={view} rd={rd} peerUrl={peerUrl} />
}
