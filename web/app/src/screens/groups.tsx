import type { ComponentChildren, TargetedFocusEvent } from 'preact'
import { useRef, useState } from 'preact/hooks'
import { api } from '../api/client'
import type { GroupMembershipMatrix, HaDevice } from '../api/types'
import { Loaded } from '../components/loaded'
import { Notice } from '../components/notice'
import { ApplyBar } from '../components/save-bar'
import { Search } from '../components/search'
import { Switch } from '../components/switch'
import { Chip, EditableName, MatrixCell } from '../components/ui'
import { ADAPTER, GROUP_COUNT, pad2 } from '../format'
import { statusOnly } from '../cluster-feed'
import { useLive } from '../hooks'
import { errorMessage, mutate, notify, saveThenApply, trackOp } from '../toast'
import { applyBar, barCount, boundLamps, differ } from './apply-bar'
import { entryDraft } from './draft-flow'
import { HaDeviceChoice, useClusterDevice } from './ha-device'
import { haDeviceReason, haDeviceShown } from './ha-device-view'
import {
  type GroupLock,
  LOCKS_UNREAD,
  cellKey,
  cellsToSave,
  gearDiffers,
  groupLocks,
  isPopoverLeft,
  linkedRefusal,
  lockHint,
  lockHref,
  lockLabel,
  lockNote,
} from './groups-view'
import { useDraft } from './use-draft'

const MATRIX_POLL_MS = 10_000

const CELLS = entryDraft<string, boolean>()

interface LocksRead {
  locks: Map<number, GroupLock>
  unread: boolean
}

const NO_LOCKS: LocksRead = { locks: new Map(), unread: false }

async function readLocks(): Promise<LocksRead> {
  try {
    const settings = await api.clusterSettings()
    const [parts, records] = await Promise.all([
      api.clusterNodeParts('channel', settings.node_number),
      api.clusterRecords('channel'),
    ])
    return { locks: groupLocks(ADAPTER, parts, records), unread: false }
  } catch {
    return { locks: new Map(), unread: true }
  }
}

function useGroupLocks(): LocksRead {
  const { data } = useLive(readLocks, ['cluster'], { intervalMs: MATRIX_POLL_MS, onEvent: statusOnly })
  return data ?? NO_LOCKS
}

function HeadButton({ g, open, children }: { g: number; open: boolean; children: ComponentChildren }) {
  return (
    <button type="button" class="ghead" aria-expanded={open}>
      G{g}
      <span class="cnt">{children}</span>
    </button>
  )
}

interface HeadDevice {
  value: HaDevice | undefined
  cluster: string | null | undefined
  onPick: (next: HaDevice) => void
}

function DeviceRow({ device }: { device: HeadDevice }) {
  if (!haDeviceShown(device.cluster, [device.value])) return null
  const reason = haDeviceReason(device.cluster)
  return (
    <>
      <span class="prow" onMouseDown={(e) => e.preventDefault()}>
        <span class="pl">HA device</span>
        <HaDeviceChoice value={device.value} cluster={device.cluster} onPick={device.onPick} />
      </span>
      {reason && <span class="pnote">{reason}</span>}
    </>
  )
}

function lampsLink(lock: GroupLock): string {
  return `Edit CH${lock.channel}'s lamps`
}

function LockedPop({ g, lock, ha, onHa, device }: { g: number; lock: GroupLock; ha: boolean; onHa: () => void; device: HeadDevice }) {
  return (
    <span class="pop" onClick={(e) => e.stopPropagation()}>
      <span class="ph">
        Group G{g} · {lock.taken ? 'taken for' : 'linked to'} CH{lock.channel}
      </span>
      <span class="pb">
        <span class="pnote">
          {lockNote(lock)}{' '}
          <a class="chref" href={lockHref(lock)}>
            {lampsLink(lock)}
          </a>
        </span>
        <span class="prow">
          <span class="pl">Home Assistant</span>
          <Switch label="Home Assistant" on={ha} onToggle={onHa} />
        </span>
        <DeviceRow device={device} />
      </span>
    </span>
  )
}

function LockedHead(p: {
  g: number
  lock: GroupLock
  count: number
  open: boolean
  ha: boolean
  device: HeadDevice
  onOpen: () => void
  onHa: () => void
}) {
  return (
    <th class="gname locked" title={`${p.lock.taken ? 'Taken for' : 'Linked to'} ${lockLabel(p.lock)}: click for the channel`} onClick={p.onOpen}>
      <HeadButton g={p.g} open={p.open}>
        CH{p.lock.channel} · {p.count}
      </HeadButton>
      {p.open && <LockedPop g={p.g} lock={p.lock} ha={p.ha} onHa={p.onHa} device={p.device} />}
    </th>
  )
}

function LockHint({ read: { locks, unread } }: { read: LocksRead }) {
  if (unread) return <Notice tone="warning">{LOCKS_UNREAD}</Notice>
  const text = lockHint(locks)
  if (!text) return null
  const entries = [...locks.entries()].sort(([a], [b]) => a - b)
  return (
    <p class="hint">
      {text}{' '}
      {entries.map(([g, lock], i) => (
        <span key={g}>
          {i > 0 && ' · '}
          <a class="chref" href={lockHref(lock)}>
            Edit CH{lock.channel}'s lamps
          </a>
        </span>
      ))}
    </p>
  )
}

interface Refusal {
  text: string
  channel: number | null
}

function RefusalLine({ refusal }: { refusal: Refusal | null }) {
  if (!refusal) return null
  return (
    <Notice tone="error">
      {refusal.text}{' '}
      {refusal.channel !== null && (
        <a class="chref" href={`#/cluster/channels/${refusal.channel}`}>
          Edit CH{refusal.channel}'s lamps
        </a>
      )}
    </Notice>
  )
}

interface OpenHeadProps {
  g: number
  grp: GroupMembershipMatrix['groups'][number]
  count: number
  open: boolean
  ha: boolean
  device: HeadDevice
  onOpen: () => void
  onName: (name: string) => void
  onClose: () => void
  onHa: () => void
}

function NamePop({ g, grp, ha, device, onName, onClose, onHa }: OpenHeadProps) {
  const isNameTyped = useRef(false)
  const closeWhenLeft = (e: TargetedFocusEvent<HTMLElement>) => {
    if (isPopoverLeft(isNameTyped.current, e.currentTarget.contains(e.relatedTarget as Node | null))) onClose()
  }
  return (
    <span class="pop" onClick={(e) => e.stopPropagation()} onFocusOut={closeWhenLeft}>
      <span class="ph">Group G{g}</span>
      <span class="pb">
        <EditableName autoFocus value={grp.name ?? ''} placeholder="unnamed" onCommit={onName} onCancel={onClose} onTyped={(isTyped) => (isNameTyped.current = isTyped)} />
        <span class="prow" onMouseDown={(e) => e.preventDefault()}>
          <span class="pl">Home Assistant</span>
          <Switch label="Home Assistant" on={ha} onToggle={onHa} />
        </span>
        <DeviceRow device={device} />
      </span>
    </span>
  )
}

function OpenHead(p: OpenHeadProps) {
  return (
    <th class={`gname${p.grp.dirty ? ' dirty' : ''}`} title="Click to rename" onClick={p.onOpen}>
      <HeadButton g={p.g} open={p.open}>
        {p.grp.name || '—'} · {p.count}
      </HeadButton>
      {p.open && <NamePop {...p} />}
    </th>
  )
}

export function Groups() {
  const { data, error, reload } = useLive(async () => {
    const [matrix, lamps, groups] = await Promise.all([
      api.groupMatrix(ADAPTER),
      api.virtualLamps(ADAPTER),
      api.groups(ADAPTER),
    ])
    const bound = boundLamps(lamps.virtual_lamps)
    const names = new Map(lamps.virtual_lamps.map((l) => [l.virtual_lamp_id, l.name]))
    const shorts = new Map(
      lamps.virtual_lamps
        .filter((l) => l.binding != null)
        .map((l) => [l.virtual_lamp_id, l.binding!.physical_short_address]),
    )
    const haEnabled = new Map(groups.groups.map((g) => [g.group_id, g.ha_entity_enabled]))
    const haDevices = new Map(groups.groups.map((g) => [g.group_id, g.ha_device]))
    return { matrix, bound, names, shorts, haEnabled, haDevices }
  }, ['groups', 'virtual_lamps'], { intervalMs: MATRIX_POLL_MS })
  const [filter, setFilter] = useState('')
  const [renaming, setRenaming] = useState<number | null>(null)
  const [refusal, setRefusal] = useState<Refusal | null>(null)
  const locksRead = useGroupLocks()
  const cluster = useClusterDevice()
  const locks = locksRead.locks
  const { edits, busy, change, discard, save, leaveBar } = useDraft({
    kind: CELLS,
    what: 'A change to the groups',
    latest: [data, locks],
    pending: (now) => (data ? cellsToSave(now, data.matrix.rows, locks) : now),
    reload,
  })

  if (!data) return <Loaded what="the group matrix" data={data} error={error} />
  const { matrix, bound, names, shorts, haEnabled, haDevices } = data

  const desiredOf = (row: GroupMembershipMatrix['rows'][number], g: number) =>
    edits.get(cellKey(row.virtual_lamp_id, g)) ?? row.desired[g]

  const rereadGroups = async (vl: number) => {
    const short = shorts.get(vl)
    if (short == null) return
    try {
      const accepted = await api.attributeReads(ADAPTER, short, { attribute_groups: ['groups'] })
      await trackOp(`Re-read groups · SA ${pad2(short)}`, accepted)
      void reload()
    } catch (e) {
      notify('Re-read groups', 'failed', errorMessage(e))
    }
  }

  const toggle = (vl: number, g: number, serverDesired: boolean) => {
    const key = cellKey(vl, g)
    change((now) => new Map([...now, [key, !(now.get(key) ?? serverDesired)]]))
  }

  const serverDirty = matrix.rows.filter(gearDiffers).length
  const gearRows = matrix.rows.map((r) => ({
    virtual_lamp_id: r.virtual_lamp_id,
    differs: gearDiffers(r),
  }))
  const bar = applyBar(edits.size, gearRows, bound)
  const localAdd = [...edits.entries()].filter(([, v]) => v).length
  const localRm = edits.size - localAdd

  const desiredCount = (g: number) =>
    matrix.rows.reduce((n, row) => n + (desiredOf(row, g) ? 1 : 0), 0)

  const explained = (group: number | null) => (e: unknown): never => {
    const why = linkedRefusal(e, group)
    if (!why) throw e
    setRefusal(why)
    throw new Error(why.text)
  }

  const saveGroupName = async (g: number, name: string) => {
    setRenaming(null)
    if (name === (matrix.groups[g]?.name ?? '')) return
    await mutate('Rename group', () => api.patchGroup(ADAPTER, g, { name }).catch(explained(g)), () => {
      setRefusal(null)
      void reload()
    })
  }

  const toggleGroupHa = async (g: number, next: boolean) => {
    await mutate('Group Home Assistant', () => api.patchGroup(ADAPTER, g, { ha_entity_enabled: next }), () => {
      void reload()
    })
  }

  const pickGroupDevice = async (g: number, next: HaDevice) => {
    await mutate('Group HA device', () => api.patchGroup(ADAPTER, g, { ha_device: next }), () => {
      void reload()
    })
  }

  const write = async (sent: ReadonlyMap<string, boolean>) => {
    const changedVls = new Set([...sent.keys()].map((k) => Number(k.split(':')[0])))
    const rows = matrix.rows
      .filter((r) => changedVls.has(r.virtual_lamp_id))
      .map((r) => ({
        virtual_lamp_id: r.virtual_lamp_id,
        desired: r.desired.map((held, g) => sent.get(cellKey(r.virtual_lamp_id, g)) ?? held),
      }))
    const outcome = await saveThenApply({
      subject: 'Group',
      save: rows.length > 0 ? () => api.patchGroupMatrix(ADAPTER, rows).catch(explained(null)) : null,
      apply: () => api.groupsApply(ADAPTER),
      nothingToApply: 'nothing to program',
    })
    if (outcome !== 'unsaved') setRefusal(null)
    return outcome !== 'unsaved'
  }

  const visibleRows = matrix.rows.filter((r) => {
    if (!filter) return true
    const name = names.get(r.virtual_lamp_id) ?? r.name
    return (
      name.toLowerCase().includes(filter.toLowerCase()) ||
      `vl ${pad2(r.virtual_lamp_id)}`.includes(filter.toLowerCase())
    )
  })

  return (
    <Loaded what="the group matrix" data={data} error={error}>
      <div class="head">
        <h1>Groups</h1>
        <span class="sub">
          Adapter {ADAPTER} · {matrix.rows.length} virtual lamps × {GROUP_COUNT} groups
        </span>
        {serverDirty > 0 && (
          <Chip cls="warn">
            {serverDirty} row{serverDirty === 1 ? '' : 's'} dirty on gear
          </Chip>
        )}
        <span class="spacer" />
        <Search label="Filter lamps" placeholder="Filter lamps…" value={filter} change={setFilter} />
      </div>

      <div class="matrix-wrap">
        <table>
          <thead>
            <tr>
              <th class="lamp">Virtual lamp</th>
              {matrix.groups.map((grp, g) => {
                const head = {
                  g,
                  count: desiredCount(g),
                  open: renaming === g,
                  ha: haEnabled.get(g) !== false,
                  onHa: () => void toggleGroupHa(g, haEnabled.get(g) === false),
                  device: { value: haDevices.get(g), cluster, onPick: (next: HaDevice) => void pickGroupDevice(g, next) },
                }
                const lock = locks.get(g)
                return lock ? (
                  <LockedHead key={g} {...head} lock={lock} onOpen={() => setRenaming((cur) => (cur === g ? null : g))} />
                ) : (
                  <OpenHead
                    key={g}
                    {...head}
                    grp={grp}
                    onOpen={() => setRenaming((cur) => (cur === null || locks.has(cur) ? g : cur))}
                    onName={(v) => void saveGroupName(g, v)}
                    onClose={() => setRenaming(null)}
                  />
                )
              })}
            </tr>
          </thead>
          <tbody>
            {visibleRows.map((row) => {
              const vl = row.virtual_lamp_id
              const isBound = bound.has(vl)
              const name = names.get(vl) || row.name
              const rowDirty =
                gearDiffers(row) || [...edits.keys()].some((k) => k.startsWith(`${vl}:`))
              return (
                <tr key={vl} class={rowDirty ? 'rowdirty' : undefined}>
                  <td class="lamp">
                    <span class="vl">VL {pad2(vl)}</span>
                    <span class={`nm${name ? '' : ' name-faint'}`}>{name || '— unnamed'}</span>
                    {!isBound && <span class="unbound">unbound</span>}
                    {rowDirty && isBound && (
                      <button
                        class="act"
                        title="Re-read the gear's group membership — heals a corrupted readback"
                        onClick={() => void rereadGroups(vl)}
                      >
                        re-read
                      </button>
                    )}
                  </td>
                  {Array.from({ length: GROUP_COUNT }, (_, g) => (
                    <td key={g}>
                      <MatrixCell
                        desired={desiredOf(row, g)}
                        applied={row.applied[g]}
                        disabled={!isBound}
                        locked={locks.has(g)}
                        onToggle={() => toggle(vl, g, row.desired[g])}
                      />
                    </td>
                  ))}
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
      <LockHint read={locksRead} />
      <RefusalLine refusal={refusal} />

      {leaveBar}
      {bar && !leaveBar && (
        <ApplyBar busy={busy} unsaved discard={bar.kind === 'edits' ? discard : undefined} save={() => void save(write)}>
          <b>{barCount(bar)}</b> {bar.kind === 'edits' ? `— ${localAdd} add · ${localRm} remove` : `${differ(bar.count)} from the gear`}
        </ApplyBar>
      )}
    </Loaded>
  )
}
