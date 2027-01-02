import { useState } from 'preact/hooks'
import type { ClusterLamp, ClusterNode, ClusterNodePart, ClusterRecord } from '../api/types'
import { FieldError } from '../components/notice'
import { Chip } from '../components/ui'
import { choicesOf } from '../components/options'
import { Select } from '../components/select'
import { SureButton } from '../components/sure-button'
import { Switch } from '../components/switch'
import { type FieldErr, LANDED, type Outcome, type Verdict, type What, outcomesOf } from './cluster-apply'
import { type Ctx, silentNode, statusNode } from './cluster-ctx'
import {
  type Chip as LampChip,
  draftedTakes,
  freeGroups,
  freeText,
  groupLocals,
  lampChips,
  pickMatches,
  offered,
  pickRows,
} from './cluster-editor-view'
import { lampAddress } from './cluster-lamps-view'
import {
  AUTO_LOCAL,
  type PartState,
  chooseAuto,
  composition,
  editLamps,
  editsInPlace,
  editPart,
  ignoreNote,
  lampsShown,
  localLabel,
  localOf,
  localOptions,
  partKey,
  partNote,
  partShown,
  recordLabel,
} from './cluster-records'
import { type StateView, partSilent, partState, wireFaultText } from './cluster-state'
import { ageText, nodeHref } from './cluster-view'

const LOCAL_NOUN = { channel: 'group', scene: 'scene' } as const
const NOT_IN = {
  channel: 'Not in this channel.',
  scene: 'Not in this scene. A node chooses its scene on its own page.',
} as const

function nodeAge(node: ClusterNode | null): string {
  if (!node) return ''
  return node.heard ? `heard ${ageText(node.age_ms)}` : `silent ${ageText(node.age_ms)}`
}

export function OpenNode({ node, label = 'Open' }: { node: ClusterNode | null; label?: string }) {
  if (!node) return null
  return (
    <a class="btn sm ghost" href={nodeHref(node)} target="_blank" rel="noopener noreferrer">
      {label}
    </a>
  )
}

export function StateMark({ view }: { view: StateView }) {
  return (
    <span class={`lampstate ${view.cls}`}>
      <span class="lampdot" />
      <span class="lamplv">{view.label}</span>
      {view.tail && <span class="lampcq">{view.tail}</span>}
    </span>
  )
}

function PartStateMark({ ctx, part, silent }: { ctx: Ctx; part: ClusterNodePart; silent: boolean }) {
  if (ctx.kind !== 'channel') return null
  const view = partState(part, silent)
  return view && <StateMark view={view} />
}

function partHead(ctx: Ctx, part: ClusterNodePart | null, shown: PartState | null): string {
  if (shown?.auto) return part?.taken ? '' : 'a free group, on Apply'
  if (!part) return ctx.kind === 'channel' ? 'not in this channel' : 'not in this scene'
  const local = localLabel(ctx.kind, localOf(part), part.adapter)
  if (part.taken) return `${local} · taken for this channel`
  return ctx.kind === 'channel' ? `${local} · linked as it is` : local
}

function NodeHead({ ctx, node, tail }: { ctx: Ctx; node: number; tail: string }) {
  const sn = statusNode(ctx, node)
  const own = node === ctx.me
  const board = own ? ctx.status?.own.board : sn?.board
  const em = tail || (own ? '' : nodeAge(sn))
  return (
    <span class="mnode">
      Node {node}
      {own ? ' · this node' : board ? ` · ${board}` : ''}
      {em && <em>{em}</em>}
    </span>
  )
}

export function WireFault({ ctx, part }: { ctx: Ctx; part: ClusterNodePart }) {
  const text = wireFaultText(ctx.kind, part, localLabel(ctx.kind, localOf(part), part.adapter), ctx.me)
  if (!text || !part.wire_fault) return null
  const node = part.wire_fault.node
  const sn = node === ctx.me ? null : statusNode(ctx, node)
  return (
    <div class="mrow">
      <FieldError>
        {text}
        {sn && (
          <>
            {' '}
            <a href={nodeHref(sn)} target="_blank" rel="noopener noreferrer">
              Open node {node}
            </a>
          </>
        )}
      </FieldError>
    </div>
  )
}

function dotClass(lamp: ClusterLamp | undefined): string {
  if (!lamp || !lamp.bound || lamp.state.error !== null) return 'ldot unknown'
  if (lamp.state.power === 'on') return 'ldot'
  return lamp.state.power === 'off' ? 'ldot off' : 'ldot unknown'
}

const CHIP_CLASS: Record<LampChip['mark'], string> = {
  written: 'mchip',
  waiting: 'mchip',
  leaving: 'mchip leaving',
  add: 'mchip add',
  remove: 'mchip rem',
}

const CHIP_WORD: Record<LampChip['mark'], string> = { written: '', waiting: 'waiting', leaving: 'leaving', add: 'to add', remove: 'to remove' }

interface ChipsProps {
  ctx: Ctx
  node: number
  chips: LampChip[]
  edit: ((fn: (ids: number[]) => number[]) => void) | null
  lastLocked: boolean
}

function LampChips({ ctx, node, chips, edit, lastLocked }: ChipsProps) {
  const lamps = ctx.aux(node).lamps ?? []
  return (
    <>
      {chips.map((c) => {
        const lamp = lamps.find((l) => l.cluster_address.lamp === c.id && l.cluster_address.adapter === 0)
        const address = lampAddress(node, 0, c.id)
        const kept = c.mark === 'remove'
        const off = !edit || ctx.busy || c.mark === 'leaving' || (lastLocked && !kept)
        return (
          <span key={c.id} class={CHIP_CLASS[c.mark]}>
            <span class={dotClass(lamp)} />
            {address} <b>{lamp?.name ?? ''}</b>
            {CHIP_WORD[c.mark] && <span class="mk">{CHIP_WORD[c.mark]}</span>}
            {edit && c.mark !== 'leaving' && (
              <button
                class="x"
                disabled={off}
                title={lastLocked && !kept ? 'The last lamp leaves with Remove, in two presses' : undefined}
                aria-label={kept ? `Keep ${address}` : `Take ${address} out`}
                onClick={() => edit((ids) => (kept ? [...ids, c.id] : ids.filter((i) => i !== c.id)))}
              >
                {kept ? '↺' : '×'}
              </button>
            )}
          </span>
        )
      })}
    </>
  )
}

interface PickerProps {
  ctx: Ctx
  node: number
  rec: ClusterRecord
  shown: number[]
  onAdd: (ids: number[]) => void
  onClose: () => void
}

function LampPicker({ ctx, node, rec, shown, onAdd, onClose }: PickerProps) {
  const [query, setQuery] = useState('')
  const [ticked, setTicked] = useState<Set<number>>(new Set())
  const aux = ctx.aux(node)
  const nameOf = (n: number) => ctx.world.records.channel.find((r) => r.number === n)?.name ?? ''
  const rows = pickRows(aux.lamps ?? [], rec.number, shown, nameOf)
  const visible = rows.filter((r) => pickMatches(r, query))
  const free = freeGroups(aux.map, draftedTakes(ctx.draft, node, ctx.world.all.channel, ctx.world.records.channel))
  const added = rows.filter((r) => ticked.has(r.id) && offered(r))
  const flip = (id: number) => setTicked((now) => {
    const next = new Set(now)
    if (!next.delete(id)) next.add(id)
    return next
  })
  return (
    <div class="picker">
      <div class="ptop">
        <input class="search" type="search" placeholder={`Find a lamp of node ${node}`} aria-label={`Find a lamp of node ${node}`}
          value={query} onInput={(e) => setQuery(e.currentTarget.value)} />
        <span class="unit">{aux.lamps === null ? `node ${node}'s lamps not read` : `${rows.length} lamps on node ${node}`}</span>
      </div>
      <div class="plist">
        {visible.map((r) => (
          <label key={r.id} class={r.state === 'unbound' || r.state === 'not_shared' ? 'prow off' : 'prow'}>
            <input type="checkbox" checked={r.state === 'in' || ticked.has(r.id)} disabled={!offered(r)}
              onChange={() => flip(r.id)} />
            <span class="a">{r.address}</span>
            <span>{r.name}</span>
            <span class="also">{r.also}</span>
          </label>
        ))}
      </div>
      <div class="pfoot">
        <span>
          <b>{added.length}</b> to add{added.length > 0 && ` · ${added.map((r) => r.name || r.address).join(', ')}`}
        </span>
        <span class="unit">· {freeText(node, free)}</span>
        <span class="mgrow" />
        <button class="btn sm ghost" onClick={onClose}>Close</button>
        <button class="btn sm primary" disabled={added.length === 0} onClick={() => { onAdd(added.map((r) => r.id)); onClose() }}>
          Add
        </button>
      </div>
    </div>
  )
}

const VERDICT_CHIP: Record<Verdict, [string, string]> = {
  done: ['verdict ok', 'done'],
  waiting: ['verdict warn', 'waiting'],
  partial: ['verdict err', 'some failed'],
  failed: ['verdict err', 'failed'],
  refused: ['verdict err', 'refused'],
  unreachable: ['verdict err', 'unreachable'],
  unknown: ['verdict', 'unknown'],
  not_applied: ['verdict err', 'not applied'],
  not_sent: ['verdict warn', 'not sent'],
  held: ['verdict', 'held back'],
  restored: ['verdict ok', 'restored'],
}

function Remedy({ ctx, err }: { ctx: Ctx; err: FieldErr | Outcome }) {
  const r = err.remedy
  if (!r) return null
  if (r.kind === 'free') {
    const free = freeGroups(ctx.aux(r.node).map, 0)
    return <> ({freeText(r.node, free)})</>
  }
  const sn = r.node === ctx.me ? null : statusNode(ctx, r.node)
  const href = r.node === ctx.me ? '#/groups' : sn ? `${nodeHref(sn)}#/groups` : null
  if (!href) return null
  return (
    <>
      {' '}
      <a href={href} target={r.node === ctx.me ? undefined : '_blank'} rel="noopener noreferrer">
        {r.node === ctx.me ? 'Groups screen' : `node ${r.node}'s Groups screen`}
      </a>
    </>
  )
}

export function OutcomeLines({ ctx, keyOf, whats }: { ctx: Ctx; keyOf: string; whats: What[] }) {
  const progress = ctx.progress[keyOf]
  const outs = outcomesOf(ctx.outcomes, keyOf).filter((o) => whats.includes(o.what))
  return (
    <>
      {ctx.busy && progress && (
        <div class="mrow">
          <span class="mout">{progress}</span>
          <span class="verdict">in progress</span>
        </div>
      )}
      {outs.map((o, i) => (
        <div class="mrow" key={i}>
          <span class="mout">
            {o.text}
            <Remedy ctx={ctx} err={o} />
            {o.word && <span class="word"> {o.word}</span>}
          </span>
          <span class={VERDICT_CHIP[o.verdict][0]}>{VERDICT_CHIP[o.verdict][1]}</span>
        </div>
      ))}
    </>
  )
}

function PendingNote({ ctx, keyOf }: { ctx: Ctx; keyOf: string }) {
  const notes = ['parts', 'lamps', 'names'].map((w) => ctx.draft.notes[`${w}:${keyOf}`]).filter(Boolean)
  if (notes.length === 0 || ctx.busy) return null
  return (
    <div class="mrow">
      <span class="mout">{notes[0]} The edit stays in its row until then.</span>
      <span class="verdict">unknown</span>
    </div>
  )
}

function RemoveButton({ ctx, rec, node, part }: { ctx: Ctx; rec: ClusterRecord; node: number; part: ClusterNodePart }) {
  const tapKey = `rm:${partKey(ctx.kind, rec, node)}`
  return (
    <SureButton
      small
      word="Remove"
      sure={ctx.armed === tapKey}
      disabled={ctx.readOnly || ctx.busy}
      tap={() => ctx.tap(tapKey, () => ctx.removePart(rec, node, part))}
    />
  )
}

function Flags({ ctx, shown, flip }: { ctx: Ctx; shown: PartState; flip: ((c: Partial<PartState>) => void) | null }) {
  const off = !flip || ctx.readOnly || ctx.busy
  return (
    <>
      <span class="flag">
        Send <Switch label="Send" on={shown.send} disabled={off} onToggle={() => flip?.({ send: !shown.send })} />
      </span>
      <span class="flag">
        Accept <Switch label="Accept" on={shown.accept} disabled={off} onToggle={() => flip?.({ accept: !shown.accept })} />
      </span>
    </>
  )
}

function ReadOnlyPart({ ctx, rec, node, part, note }: { ctx: Ctx; rec: ClusterRecord; node: number; part: ClusterNodePart | null; note: string | null }) {
  const sn = node === ctx.me ? null : statusNode(ctx, node)
  const chips = part ? lampChips(part, part.lamps.filter((m) => m.mark !== 'leaving').map((m) => m.virtual_lamp_id), false) : []
  return (
    <>
      <div class="mrow">
        <NodeHead ctx={ctx} node={node} tail={silentNode(ctx, node) ? nodeAge(sn) : ''} />
        {part ? (
          <>
            <span class="mono">{localLabel(ctx.kind, localOf(part), part.adapter)}</span>
            {chips.length > 0 && <span class="mchips"><LampChips ctx={ctx} node={node} chips={chips} edit={null} lastLocked={false} /></span>}
            <span class="flag">{part.send ? 'sends' : 'does not send'}</span>
            <span class="flag">{part.accept ? 'accepts' : 'does not accept'}</span>
            {part.source === 'stale' && <Chip cls="muted">as last heard</Chip>}
            <PartStateMark ctx={ctx} part={part} silent={partSilent(part, ctx.status)} />
          </>
        ) : (
          <span class="mnote">{NOT_IN[ctx.kind]}</span>
        )}
        {note && <span class="mnote">{note}</span>}
        <span class="mgrow" />
        <OpenNode node={sn} />
      </div>
      {part && <WireFault ctx={ctx} part={part} />}
      {part && !part.accept && node !== ctx.me && (
        <div class="mrow">
          <span class="mnote">{ignoreNote(ctx.kind, rec.number, node)}</span>
        </div>
      )}
    </>
  )
}

function readOnlyReason(ctx: Ctx, node: number, part: ClusterNodePart | null): string | null | false {
  if (silentNode(ctx, node) || part?.source === 'stale') return 'Silent: its lamps can be changed when it answers again.'
  if (ctx.readOnly) return null
  if (ctx.kind === 'scene' && node !== ctx.me) return null
  return false
}

function localsFor(ctx: Ctx, node: number) {
  return node === ctx.me ? ctx.world.locals[ctx.kind] : groupLocals(ctx.aux(node).map)
}

function PartError({ ctx, err }: { ctx: Ctx; err: FieldErr | undefined }) {
  if (!err) return null
  return (
    <FieldError>
      {err.text}
      <Remedy ctx={ctx} err={err} />
    </FieldError>
  )
}

interface EditProps {
  ctx: Ctx
  rec: ClusterRecord
  node: number
  part: ClusterNodePart | null
}

function useEditPart({ ctx, rec, node, part }: EditProps) {
  const key = partKey(ctx.kind, rec, node)
  const shown = partShown(ctx.draft, key, part)
  const lamps = lampsShown(ctx.draft, key, part)
  const flip = (change: Partial<PartState>) => ctx.edit((d) => editPart(d, key, part, change), key)
  const pick = (local: number | null) =>
    ctx.edit((d) => (local === AUTO_LOCAL ? chooseAuto(d, key, part) : editPart(d, key, part, { local, auto: false })), key)
  const editIds = (fn: (ids: number[]) => number[]) =>
    ctx.edit((d) => {
      const now = partShown(d, key, part)
      const base = now.auto || editsInPlace(now, part) ? d : chooseAuto(d, key, part)
      return editLamps(base, key, part, fn)
    }, key)
  return { key, shown, lamps, flip, pick, editIds }
}

function autoNote(ctx: Ctx, node: number): string {
  const free = freeGroups(ctx.aux(node).map, draftedTakes(ctx.draft, node, ctx.world.all.channel, ctx.world.records.channel))
  return `takes a free DALI group on node ${node}: ${freeText(node, free)} · Send and Accept on once taken`
}

function chipsOf(part: ClusterNodePart | null, shown: PartState, lamps: number[]): { chips: LampChip[]; editable: boolean } {
  if (shown.auto || editsInPlace(shown, part)) return { chips: lampChips(part, lamps, shown.auto), editable: true }
  return { chips: [], editable: false }
}

function EditPart(p: EditProps) {
  const { ctx, rec, node, part } = p
  const e = useEditPart(p)
  const [picking, setPicking] = useState(false)
  const taken = part?.taken === true
  const channel = ctx.kind === 'channel'
  const { chips, editable } = channel ? chipsOf(part, e.shown, e.lamps) : { chips: [], editable: false }
  const addable = channel && (e.shown.auto || editsInPlace(e.shown, part) || (part === null && e.shown.local === null))
  const errs = ctx.errs[e.key] ?? {}
  const err = errs.part ?? errs.lamps ?? errs.step
  const options = withShown(localOptions({ kind: ctx.kind, locals: localsFor(ctx, node), parts: ctx.world.all[ctx.kind], draft: ctx.draft, key: e.key, node, hasPart: part !== null }), ctx.kind, e.shown.local)
  const sameAsServer = part !== null && !e.shown.auto && e.shown.local === localOf(part)
  const off = ctx.readOnly || ctx.busy
  return (
    <>
      <div class="mrow">
        <NodeHead ctx={ctx} node={node} tail={partHead(ctx, part, e.shown)} />
        {!taken && (
          <Select label={`Node ${node}'s ${LOCAL_NOUN[ctx.kind]} in ${recordLabel(ctx.kind, rec.number)}`}
            value={e.shown.auto ? AUTO_LOCAL : e.shown.local} choices={choicesOf(options)}
            dirty={e.key in ctx.draft.parts} bad={err !== undefined} disabled={off} pick={e.pick} />
        )}
        {(chips.length > 0 || addable) && (
          <span class="mchips">
            <LampChips ctx={ctx} node={node} chips={chips} edit={editable ? e.editIds : null} lastLocked={(taken || sameAsServer) && e.lamps.length <= 1} />
            {addable && (
              <button class={picking ? 'btn sm primary' : 'btn sm'} disabled={off} onClick={() => { ctx.want([node]); setPicking(!picking) }}>
                Add lamps
              </button>
            )}
          </span>
        )}
        {(taken || (e.shown.local !== null && !e.shown.auto)) && <Flags ctx={ctx} shown={e.shown} flip={off ? null : e.flip} />}
        {part && sameAsServer && <PartStateMark ctx={ctx} part={part} silent={false} />}
        {part && sameAsServer && !off && part.lamps.some((m) => m.mark !== 'written') && (
          <button class="btn sm" onClick={() => ctx.writeAgain(rec, node, composition(part))}>Write again</button>
        )}
        {part && sameAsServer && <RemoveButton ctx={ctx} rec={rec} node={node} part={part} />}
        {ctx.kind === 'scene' && e.shown.local !== null && node === ctx.me && (
          <a class="btn sm ghost" href={`#/scenes/${e.shown.local}`}>Edit scene</a>
        )}
        {node !== ctx.me && <OpenNode node={statusNode(ctx, node)} />}
        <PartError ctx={ctx} err={err} />
        {picking && (
          <LampPicker ctx={ctx} node={node} rec={rec} shown={e.lamps} onAdd={(ids) => e.editIds((now) => [...now, ...ids])} onClose={() => setPicking(false)} />
        )}
      </div>
      {part && <WireFault ctx={ctx} part={part} />}
      <OutcomeLines ctx={ctx} keyOf={e.key} whats={['part', 'lamps', 'step']} />
      <PendingNote ctx={ctx} keyOf={e.key} />
      <PartNotes ctx={ctx} rec={rec} node={node} shown={e.shown} linked={part !== null && !taken && sameAsServer} />
    </>
  )
}

function PartNotes({ ctx, rec, node, shown, linked }: { ctx: Ctx; rec: ClusterRecord; node: number; shown: PartState; linked: boolean }) {
  const own = node === ctx.me
  const notes = [
    shown.auto ? autoNote(ctx, node) : partNote(ctx.kind, rec.number, shown, linked, own),
    !own && shown.local !== null && !shown.auto && !shown.accept ? ignoreNote(ctx.kind, rec.number, node) : null,
  ].filter((n): n is string => n !== null)
  if (notes.length === 0) return null
  return (
    <div class="mrow">
      <span class="mnote">{notes.join(' ')}</span>
    </div>
  )
}

function withShown(options: { value: number | null; label: string }[], kind: Ctx['kind'], local: number | null) {
  if (local === null || options.some((o) => o.value === local)) return options
  return [...options, { value: local, label: localLabel(kind, local) }]
}

export function NodePart({ ctx, rec, node, part }: EditProps) {
  if (ctx.world.unread[ctx.kind].includes(node) && !part) {
    return (
      <div class="mrow">
        <NodeHead ctx={ctx} node={node} tail="not read" />
        <span class="mnote">Its parts could not be read, so nothing is drawn or offered for node {node} until they are.</span>
      </div>
    )
  }
  const reason = readOnlyReason(ctx, node, part)
  if (reason !== false) return <ReadOnlyPart ctx={ctx} rec={rec} node={node} part={part} note={reason} />
  return <EditPart ctx={ctx} rec={rec} node={node} part={part} />
}

export function landedOrPending(o: Outcome): boolean {
  return LANDED.has(o.verdict) || o.verdict === 'unknown'
}
