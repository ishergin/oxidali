import type { ComponentChildren } from 'preact'
import { useEffect, useState } from 'preact/hooks'
import { ApiError, api } from '../api/client'
import type { ClusterInfo, ClusterNode, ClusterOwn, ClusterSettings, ClusterStatus } from '../api/types'
import { ChipSet } from '../components/chips'
import { type StatusRead, useClusterInfo, useClusterStatus } from '../cluster-feed'
import { Loaded } from '../components/loaded'
import { Notice } from '../components/notice'
import { NumberText } from '../components/number-text'
import { Card, EditableText, FieldRow, useConfirmTap } from '../components/ui'
import { choicesOf } from '../components/options'
import { Select } from '../components/select'
import { Switch } from '../components/switch'
import { type SettingsDraft, useSettingsDraft, useTick } from '../hooks'
import { errorMessage, notify } from '../toast'
import { PORTS, typedNumber } from '../typed'
import { Dim, StandbyBanner, VerdictChip, refusalFrom, usePeerUrl } from './cluster-shared'
import {
  BLOCK_HINT,
  FOREIGN_HOLD,
  UNPROTECTED_VERDICT,
  type ClusterField,
  type Draft,
  NO_DRAFT,
  type Refusal,
  blockVerdict,
  clipName,
  contestWayOut,
  draftOnRead,
  editDraft,
  executorVerdict,
  forgetLabel,
  forgetRefusal,
  forgettable,
  heardVerdict,
  ignoredReason,
  inListeningRound,
  nodeHref,
  nodeNumberOptions,
  nodesEmptyText,
  nodeSummary,
  ownVerdict,
  pinReason,
  settingsShown,
  sharesWire,
  showsHomeAssistant,
  unprotectedText,
  unsavedLine,
  wireOptions,
} from './cluster-view'
import { fieldPatch, withoutSent } from './field-edits'
import { SettingsActions } from './field-settings'
import { SETTINGS_DRAFT, useLeaveGuard } from './leave-guard'
import { applyDraft } from './settings-draft'
import { ownPublisherLine } from './home-assistant-view'

type Edit = (change: Partial<ClusterSettings>) => void

function FieldError({ refusal, field }: { refusal: Refusal | null; field: ClusterField }) {
  if (refusal?.field !== field) return null
  return (
    <span class="fielderr">
      {refusal.text}
    </span>
  )
}

interface PanelProps {
  s: ClusterSettings
  edit: Edit
  refusal: Refusal | null
  readOnly: boolean
}

function ThisNode({
  s,
  edit,
  refusal,
  readOnly,
  status,
  info,
  storedPort,
}: PanelProps & { status: ClusterStatus | null; info: ClusterInfo | null; storedPort: number }) {
  return (
    <Card title="This node">
      <FieldRow
        label="Enabled"
        hint="Off by default. Talks to the other nodes over this network; only the active board of a pair transmits."
      >
        <Switch label="Enabled" on={s.enabled} disabled={readOnly} onToggle={() => edit({ enabled: !s.enabled })} />
      </FieldRow>
      <FieldRow
        label="Cluster name"
        hint="Required to enable. Boards with another name are ignored, and listed below."
      >
        <EditableText
          bad={refusal?.field === 'cluster_name'}
          value={s.cluster_name}
          label="Cluster name"
          disabled={readOnly}
          onCommit={(raw) => edit({ cluster_name: clipName(raw) })}
        />
        <FieldError refusal={refusal} field="cluster_name" />
      </FieldRow>
      <NodeNumberRow s={s} edit={edit} refusal={refusal} readOnly={readOnly} status={status} info={info} />
      <ContestRow status={status} />
      <PortRow s={s} edit={edit} refusal={refusal} readOnly={readOnly} />
      <StatusRows own={status?.own} storedPort={storedPort} />
    </Card>
  )
}

function StatusRows({ own, storedPort }: { own: ClusterOwn | undefined; storedPort: number }) {
  const block = own ? blockVerdict(own) : null
  const listening = own !== undefined && own.block === 'listening' && inListeningRound(own)
  return (
    <>
      <FieldRow label="Status" hint={own?.board ? <span class="mono">{own.board}</span> : undefined}>
        {own ? <VerdictChip v={ownVerdict(own, storedPort)} /> : <span class="unit">reading…</span>}
      </FieldRow>
      {block && (
        <FieldRow label="Channel and scene numbers" hint={listening ? BLOCK_HINT : undefined}>
          <VerdictChip v={block} />
        </FieldRow>
      )}
      <FaceRow own={own} />
    </>
  )
}

function FaceRow({ own }: { own: ClusterOwn | undefined }) {
  const face = ownPublisherLine(own)
  if (!face) return null
  return (
    <FieldRow
      label="Home Assistant publisher"
      hint={
        <>
          The node that publishes the cluster’s channels and scenes.{' '}
          <a href="#/settings/home-assistant">Settings &rsaquo; Home Assistant</a>.
        </>
      }
    >
      <VerdictChip v={face} />
    </FieldRow>
  )
}

function NodeNumberRow({
  s,
  edit,
  refusal,
  readOnly,
  status,
  info,
}: PanelProps & { status: ClusterStatus | null; info: ClusterInfo | null }) {
  const pinned = pinReason(info, status?.own)
  return (
    <FieldRow label="Node number" hint={pinned ?? '0–7, one per installation. Both boards of a pair share it.'}>
      <Select
        label="Node number"
        value={s.node_number}
        choices={choicesOf(nodeNumberOptions(status, s.node_number))}
        disabled={readOnly || pinned !== null}
        bad={refusal?.field === 'node_number'}
        pick={(n) => n !== null && edit({ node_number: n })}
      />
      <FieldError refusal={refusal} field="node_number" />
    </FieldRow>
  )
}

function ContestRow({ status }: { status: ClusterStatus | null }) {
  const way = contestWayOut(status)
  if (!way) return null
  return (
    <FieldRow label="Number contested" hint={way.text}>
      <VerdictChip v={way.verdict} />
      {way.partner && (
        <a
          class="btn sm"
          href={nodeHref(way.partner)}
          target="_blank"
          rel="noopener noreferrer"
          aria-label={`Open ${way.partner.board}`}
        >
          Open
        </a>
      )}
    </FieldRow>
  )
}

function PortRow({ s, edit, readOnly }: PanelProps) {
  return (
    <FieldRow label="Port" hint="UDP, 1–65535, the same on every node.">
      <NumberText label="Port" value={s.port} disabled={readOnly} read={(raw) => typedNumber(raw, PORTS)} change={(port) => edit({ port })} />
    </FieldRow>
  )
}

function NodeRow({
  node,
  status,
  readOnly,
  armed,
  sinceReadMs,
  onForget,
}: {
  node: ClusterNode
  status: ClusterStatus
  readOnly: boolean
  sinceReadMs: number
  armed: boolean
  onForget: () => void
}) {
  return (
    <tr>
      <td class="mono">{node.node}</td>
      <td class="mono">{node.board}</td>
      <td class="mono">{node.address}</td>
      <td>
        <VerdictChip v={heardVerdict(node, sinceReadMs)} />
      </td>
      <td>
        {nodeSummary(node, status.own).map((v) => (
          <VerdictChip key={v.text} v={v} />
        ))}
        {showsHomeAssistant(node) && <span class="unit"> has cluster publishing on</span>}
      </td>
      <td class="acts-col">
        <RowActions node={node} readOnly={readOnly} armed={armed} onForget={onForget} />
      </td>
    </tr>
  )
}

function RowActions({
  node,
  readOnly,
  armed,
  onForget,
}: {
  node: ClusterNode
  readOnly: boolean
  armed: boolean
  onForget: () => void
}) {
  return (
    <span class="acts">
      <a
        class="btn sm"
        href={nodeHref(node)}
        target="_blank"
        rel="noopener noreferrer"
        aria-label={`Open node ${node.node}`}
      >
        Open
      </a>
      {forgettable(node, readOnly) && (
        <button
          class={armed ? 'btn sm sure' : 'btn sm danger'}
          aria-label={`${forgetLabel(armed)} node ${node.node}`}
          onClick={onForget}
        >
          {forgetLabel(armed)}
        </button>
      )}
    </span>
  )
}

const AGE_TICK_MS = 1000

function NodesHead() {
  return (
    <thead>
      <tr>
        <th>Node</th>
        <th>Board</th>
        <th>Address</th>
        <th>Heard</th>
        <th>Settings</th>
        <th class="acts-col" />
      </tr>
    </thead>
  )
}

async function forgetNode(node: number): Promise<void> {
  const title = `Forget node ${node}`
  try {
    await api.forgetClusterNode(node)
    notify(title, 'succeeded', 'Forgotten')
  } catch (e) {
    const status = e instanceof ApiError ? e.status : undefined
    notify(title, 'failed', forgetRefusal(node, status, e instanceof ApiError ? e.message : errorMessage(e)))
  }
}

function NodesHeard({
  read,
  readOnly,
  reload,
}: {
  read: StatusRead | null
  readOnly: boolean
  reload: () => Promise<void>
}) {
  const [armed, tap] = useConfirmTap<string>()
  const status = read?.status ?? null
  const now = useTick(AGE_TICK_MS, (status?.nodes.length ?? 0) > 0)
  const forget = (node: number) => void forgetNode(node).then(reload)
  return (
    <Card title="Nodes heard">
      {!status || status.nodes.length === 0 ? (
        <p class="empty">{nodesEmptyText(status)}</p>
      ) : (
        <div class="table-wrap">
          <table>
            <NodesHead />
            <tbody>
              {status.nodes.map((node) => (
                <NodeRow
                  key={node.node}
                  node={node}
                  status={status}
                  readOnly={readOnly}
                  armed={armed === String(node.node)}
                  sinceReadMs={read ? now - read.at : 0}
                  onForget={() => tap(String(node.node), () => forget(node.node))}
                />
              ))}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}

function Ignored({ status }: { status: ClusterStatus | null }) {
  if (!status || status.ignored.length === 0) return null
  return (
    <Card title="Heard, but not part of this cluster">
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Board</th>
              <th>Address</th>
              <th>Why it is ignored</th>
            </tr>
          </thead>
          <tbody>
            {status.ignored.map((row) => {
              const why = ignoredReason(row, status)
              return (
                <tr key={row.board}>
                  <td class="mono">{row.board}</td>
                  <td class="mono">{row.address}</td>
                  <td>
                    {why.text}
                    {why.name !== null && <span class="mono">{why.name}</span>}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </Card>
  )
}

const SOURCES: [keyof ClusterSettings & `forward_${string}`, string][] = [
  ['forward_operator', 'Operator'],
  ['forward_home_assistant', 'Home Assistant'],
  ['forward_hcl', 'HCL'],
  ['forward_rules', 'Rules'],
  ['forward_foreign_master', 'Foreign master'],
]

function Forwarding({ s, edit, readOnly, status }: PanelProps & { status: ClusterStatus | null }) {
  const hold = s.forward_foreign_master && sharesWire(status?.own, status?.nodes ?? [], s.wire_same_as)
  return (
    <Card title="Forward group commands given by">
      <FieldRow
        stacked
        label="Sources"
        hint="Commands to this node's own groups go to the cluster when their source is on. Rules forwards what this node's rules do to its own groups."
      >
        <ChipSet
          label="Sources"
          choices={SOURCES}
          on={SOURCES.map(([key]) => key).filter((key) => s[key])}
          disabled={readOnly}
          toggle={(key) => edit({ [key]: !s[key] })}
        />
      </FieldRow>
      {hold && <p class="hint">{FOREIGN_HOLD}</p>}
    </Card>
  )
}

function ShareAccept({ s, edit, readOnly }: PanelProps) {
  return (
    <Card title="Share and accept">
      <FieldRow
        label="Send “all lamps” commands"
        hint="A broadcast given on this node's DALI bus is sent to every node."
      >
        <Switch label="Send “all lamps” commands"
          on={s.send_all_lamps}
          disabled={readOnly}
          onToggle={() => edit({ send_all_lamps: !s.send_all_lamps })}
        />
      </FieldRow>
      <FieldRow
        label="Accept “all lamps” commands"
        hint="A cluster-wide “all” becomes a broadcast on this node's DALI bus."
      >
        <Switch label="Accept “all lamps” commands"
          on={s.accept_all_lamps}
          disabled={readOnly}
          onToggle={() => edit({ accept_all_lamps: !s.accept_all_lamps })}
        />
      </FieldRow>
      <FieldRow
        label="Share input events"
        hint="Key presses and sensor reports of this node's input devices reach the other nodes, which list them under Control → Cluster → Inputs. This changes no light by itself."
      >
        <Switch label="Share input events"
          on={s.share_input_events}
          disabled={readOnly}
          onToggle={() => edit({ share_input_events: !s.share_input_events })}
        />
      </FieldRow>
    </Card>
  )
}

function UnprotectedRow({ status, protectedHere }: { status: ClusterStatus | null; protectedHere: boolean }) {
  const text = status ? unprotectedText(status.own, status.nodes, protectedHere) : null
  if (!text) return null
  return (
    <FieldRow label="Foreign master" hint={text}>
      <VerdictChip v={UNPROTECTED_VERDICT} />
    </FieldRow>
  )
}

function DaliBus({
  s,
  edit,
  refusal,
  readOnly,
  status,
  stored,
}: PanelProps & { status: ClusterStatus | null; stored: boolean }) {
  return (
    <Card title="DALI bus">
      <FieldRow
        label="This node's DALI bus"
        hint="Leave it on “own bus” unless another node is wired to the same DALI bus. One node of a shared bus keeps “own bus”; the others choose that node."
      >
        <Select
          label="DALI bus"
          value={s.wire_same_as}
          choices={choicesOf(wireOptions(status, s.node_number, s.wire_same_as))}
          disabled={readOnly}
          bad={refusal?.field === 'wire_same_as'}
          pick={(wire) => edit({ wire_same_as: wire })}
        />
        <FieldError refusal={refusal} field="wire_same_as" />
      </FieldRow>
      <FieldRow
        label="On the shared bus"
        hint="Only one node of a bus carries out cluster commands and forwards the foreign master."
      >
        {status ? <VerdictChip v={executorVerdict(status.own)} /> : <span class="unit">reading…</span>}
      </FieldRow>
      <UnprotectedRow status={status} protectedHere={stored} />
      <FieldRow
        label="Loop protection"
        hint="Cannot be turned off while the foreign master is forwarded and the bus is shared."
      >
        <Switch label="Loop protection"
          on={s.wire_protection}
          disabled={readOnly}
          onToggle={() => edit({ wire_protection: !s.wire_protection })}
        />
        <FieldError refusal={refusal} field="wire_protection" />
      </FieldRow>
    </Card>
  )
}

interface ClusterDraft {
  draft: Draft
  edit: Edit
  discard: () => void
  apply: () => void
}

function useClusterDraft(
  data: ClusterSettings | null,
  busy: boolean,
  save: SettingsDraft<ClusterSettings>['save'],
): ClusterDraft {
  const [draft, setDraft] = useState<Draft>(NO_DRAFT)
  useEffect(() => {
    if (data) setDraft((now) => draftOnRead(now, data))
  }, [data])
  const edit: Edit = (change) => {
    if (data) setDraft((now) => editDraft(now, change, data, busy))
  }
  const apply = () =>
    void save('Cluster settings', async () => {
      if (!data || !draft.edits) return
      setDraft((now) => ({ ...now, refusal: null }))
      try {
        const edits = draft.edits
        const saved = await applyDraft<ClusterSettings>({ base: data, edits }, api.clusterSettings, api.patchClusterSettings)
        setDraft((now) => ({ ...now, edits: now.edits && withoutSent(now.edits, edits) }))
        return saved
      } catch (e) {
        setDraft((now) => ({ ...now, refusal: refusalFrom(e) }))
        throw e
      }
    })
  return { draft, edit, discard: () => setDraft(NO_DRAFT), apply }
}

function ClusterHead({ children }: { children: ComponentChildren }) {
  return (
    <div class="head">
      <h1>Cluster</h1>
      <span class="sub">
        Up to eight controllers in one Ethernet segment act as one lighting system. Channels and
        scenes of the cluster live under Control; this page holds this node's own parameters.
      </span>
      {children}
    </div>
  )
}

const STANDBY_TEXT =
  'This board is the standby of its pair: the settings come from the active board and are replaced every 30 s.'

export function SettingsCluster() {
  const { data, error, busy, save } = useSettingsDraft(() => api.clusterSettings())
  const { read, reload } = useClusterStatus()
  const { info } = useClusterInfo()
  const { draft, edit, discard, apply } = useClusterDraft(data, busy, save)
  const peerUrl = usePeerUrl(data?.read_only ?? false)
  const patch = data && draft.edits && !data.read_only ? fieldPatch(draft.edits, data) : {}
  const dirty = Object.keys(patch).length
  const [, leaveBar] = useLeaveGuard(dirty > 0 ? SETTINGS_DRAFT : null, discard)
  if (!data) return <Loaded what="the cluster settings" data={data} error={error} />
  const readOnly = data.read_only
  const status = read?.status ?? null
  const refusal = draft.refusal
  const props: PanelProps = { s: settingsShown(draft, data), edit, refusal, readOnly }

  return (
    <Loaded what="the cluster settings" data={data} error={error}>
      <ClusterHead>
        {!readOnly && <SettingsActions busy={busy} dirty={dirty} fields={unsavedLine(patch)} discard={discard} apply={apply} />}
      </ClusterHead>
      {readOnly && <StandbyBanner peerUrl={peerUrl}>{STANDBY_TEXT}</StandbyBanner>}
      {refusal && (
        <Notice tone="error">
          Not saved: {refusal.text}
        </Notice>
      )}
      <Dim on={readOnly}>
        <ThisNode {...props} status={status} info={info} storedPort={data.port} />
      </Dim>
      <NodesHeard read={read} readOnly={readOnly} reload={reload} />
      <Ignored status={status} />
      <Dim on={readOnly}>
        <Forwarding {...props} status={status} />
        <ShareAccept {...props} />
        <DaliBus {...props} status={status} stored={data.wire_protection} />
      </Dim>
      {leaveBar}
    </Loaded>
  )
}
