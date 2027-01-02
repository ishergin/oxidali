import { useState } from 'preact/hooks'
import { api } from '../api/client'
import { ADAPTER, GROUP_COUNT, LEVEL_MAX } from '../format'
import type {
  ControllerTime,
  HclAlgorithm,
  HclLevelMode,
  HclOverride,
  HclOverrideTarget,
  HclSchedule,
  HclSchedulePoint,
  HclTarget,
  HclTimeRef,
  Weekday,
} from '../api/types'
import { Loaded } from '../components/loaded'
import { Clock, NumberText } from '../components/number-text'
import type { Choice } from '../components/options'
import { Select } from '../components/select'
import { Card, EditableText, SelChip, useConfirmTap } from '../components/ui'
import { usePoll } from '../hooks'
import { nav, releaseRoute } from '../router'
import { errorMessage, mutateBusy, notify, opCommitted, trackOp } from '../toast'
import { KELVINS, LEVELS, typedNumber, typedOptional } from '../typed'
import { fieldDraft } from './draft-flow'
import { fieldPatch, fieldsOnScreen } from './field-edits'
import { type CurveVertex, cctSamples, curveLines, levelSamples } from './hcl-curve'
import {
  type Coordinates,
  firstProblem,
  type FormProblems,
  formOf,
  problemsOf,
  type ScheduleForm,
  schedulePatch,
  typedCoordinate,
  typedSunOffset,
  withPoint,
  withTimeRef,
} from './hcl-form'
import { onlyColourHere } from './hcl-row-view'
import { hhmm, localNow, type LocalNow, MINUTES_PER_DAY, minutesAt, nextPointText, WEEKDAY_LABEL, WEEKDAYS } from './hcl-when'
import { useDraft } from './use-draft'

const POLL_MS = 5000
const MAX_TARGETS = 16
const MAX_POINTS = 24
const SCHEDULE = fieldDraft<ScheduleForm>()
const TIME_REFS: Choice<HclTimeRef>[] = [
  ['absolute', 'absolute'],
  ['sunrise', 'sunrise'],
  ['sunset', 'sunset'],
]
const LEVEL_MODES: Choice<HclLevelMode>[] = [
  ['absolute', 'absolute'],
  ['last_active', 'last active'],
  ['none', 'none'],
]
const SCOPES: Choice<HclTarget['scope']>[] = [
  ['group', 'group'],
  ['broadcast', 'broadcast'],
]
const CURVE_W = 720
const CURVE_H = 168
const CURVE_TOP = 10
const CURVE_BASE = 130
const CCT_FLOOR_K = 2000
const CCT_SPAN_K = 3000

function targetSummary(targets: HclTarget[]): string {
  return targets
    .map((t) =>
      t.scope === 'broadcast'
        ? `A${t.adapter_id}: broadcast`
        : `A${t.adapter_id}: ${(t.group_ids ?? []).map((g) => `G${g}`).join(', ')}`,
    )
    .join(' · ')
}

function overrideTargetSummary(targets: HclOverrideTarget[]): string {
  return targets
    .map((t) =>
      t.scope === 'broadcast'
        ? `broadcast on A${t.adapter_id}`
        : `G${t.group_id} on A${t.adapter_id}`,
    )
    .join(', ')
}

function OverrideStrip({
  override,
  busy,
  onResume,
}: {
  override: HclOverride | null
  busy: boolean
  onResume: () => void
}) {
  if (!override?.suspended) return null
  const since =
    override.since_local_minutes === undefined ? null : hhmm(override.since_local_minutes)
  return (
    <div class="standdown">
      <span class="ico">‖</span>
      <span class="txt">
        Standing down{since && <> since <b>{since}</b></>} —{' '}
        <span class="g">{overrideTargetSummary(override.targets)}</span> was set by hand, so
        this schedule stops driving it until midnight. A lamp a room lights “by HCL” goes on
        following it until its own brightness is set by hand.
      </span>
      <span class="spacer" />
      <button class="btn ghost" disabled={busy} onClick={onResume}>
        Resume now
      </button>
    </div>
  )
}

function TimeGate({ time }: { time: ControllerTime | null }) {
  if (!time || time.synced) return null
  return (
    <div class="banner warn">
      <span class="ico">⚠</span>
      <span class="txt">
        <b>Controller clock is not synchronised</b> — every schedule is paused.
        <span class="sub">
          A schedule acts on local time of day; without an anchored clock it stays silent
          rather than guessing. Set the time in{' '}
          <a href="#/settings/time">Settings &rsaquo; Time</a> or wait for SNTP.
        </span>
      </span>
    </div>
  )
}

export function HclSchedules() {
  const { data, error, reload } = usePoll(async () => {
    const [list, time] = await Promise.all([api.hclSchedules(), api.time()])
    const overrides = new Map<string, HclOverride>()
    await Promise.all(
      list.schedules.map(async (s) => {
        overrides.set(s.schedule_id, await api.hclOverride(s.schedule_id))
      }),
    )
    return { list, time, overrides }
  }, POLL_MS)
  const [busy, setBusy] = useState(false)

  if (!data) return <Loaded what="the schedules" data={data} error={error} />
  const { list, time, overrides } = data

  const resume = async (scheduleId: string) => {
    await mutateBusy(`Schedule ${scheduleId}`, setBusy, () => api.clearHclOverride(scheduleId), reload)
  }

  const toggle = async (s: HclSchedule) => {
    setBusy(true)
    try {
      const committed = opCommitted(
        await trackOp(
          `Schedule ${s.schedule_id}`,
          await api.patchHclSchedule(s.schedule_id, { enabled: !s.enabled }),
        ),
      )
      if (committed) void reload()
    } catch (e) {
      notify(`Schedule ${s.schedule_id}`, 'failed', errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  const create = async () => {
    setBusy(true)
    try {
      const created = await api.createHclSchedule(blankSchedule())
      if (!opCommitted(await trackOp('New schedule', created))) return
      nav(`/hcl/${created.schedule_id}`)
    } catch (e) {
      notify('New schedule', 'failed', errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Loaded what="the schedules" data={data} error={error}>
      <div class="crumbs">Adapter {ADAPTER} / HCL schedules</div>
      <div class="head">
        <h1>HCL schedules</h1>
        <span class="sub">
          {list.schedules.length} schedule{list.schedules.length === 1 ? '' : 's'} · {list.schedules.filter((s) => s.enabled).length} enabled
        </span>
        <span class="spacer" />
        <button class="btn primary" disabled={busy} onClick={create}>
          New schedule
        </button>
      </div>

      <TimeGate time={time} />

      {list.schedules.length === 0 ? (
        <div class="empty">
          No schedules yet. A schedule drives colour temperature and brightness across the
          day on groups or the whole bus.
        </div>
      ) : (
        <div class="hcl-list">
          {list.schedules.map((s) => (
            <ScheduleCard
              key={s.schedule_id}
              schedule={s}
              override={overrides.get(s.schedule_id) ?? null}
              now={localNow(time)}
              busy={busy}
              onToggle={() => void toggle(s)}
              onResume={() => void resume(s.schedule_id)}
            />
          ))}
        </div>
      )}
    </Loaded>
  )
}

function ScheduleCard({
  schedule,
  override,
  now,
  busy,
  onToggle,
  onResume,
}: {
  schedule: HclSchedule
  override: HclOverride | null
  now: LocalNow | null
  busy: boolean
  onToggle: () => void
  onResume: () => void
}) {
  const next = nextPointText(schedule, now)
  const suspended = override?.suspended === true
  return (
    <div class={schedule.enabled ? 'hcl-card' : 'hcl-card paused'}>
      <div class="crow">
        <button
          class={schedule.enabled ? 'toggle on' : 'toggle'}
          disabled={busy}
          aria-label={schedule.enabled ? 'Disable schedule' : 'Enable schedule'}
          onClick={onToggle}
        >
          <i />
        </button>
        <a class="sid" href={`#/hcl/${schedule.schedule_id}`}>
          {schedule.schedule_id}
        </a>
        <span class="algo">{schedule.algorithm}</span>
        <span class="spacer" />
        <span class="days">
          {WEEKDAYS.map((d) => (
            <span key={d} class={schedule.active_days.includes(d) ? 'day on' : 'day'}>
              {WEEKDAY_LABEL[d]}
            </span>
          ))}
        </span>
      </div>
      <div class="meta">
        <div>
          <div class="k">Targets</div>
          <div class="v">{targetSummary(schedule.targets) || '—'}</div>
        </div>
        <div>
          <div class="k">Points</div>
          <div class="v">{schedule.points.length}</div>
        </div>
        <div>
          <div class="k">Next point</div>
          {schedule.enabled && next ? (
            <div class={suspended ? 'v held' : 'v next'}>{next}</div>
          ) : (
            <div class="v paused">{schedule.enabled ? '—' : 'disabled'}</div>
          )}
        </div>
      </div>
      <OverrideStrip override={override} busy={busy} onResume={onResume} />
    </div>
  )
}

function blankSchedule(): Partial<HclSchedule> {
  return {
    enabled: false,
    algorithm: 'stepped',
    active_days: [...WEEKDAYS],
    location: null,
    targets: [{ adapter_id: 0, scope: 'broadcast' }],
    points: [
      {
        time_ref: 'absolute',
        offset_minutes: 480,
        level_mode: 'absolute',
        level: 128,
        color_temperature_kelvin: 3000,
      },
    ],
  }
}

function DayCurve({ points, algorithm }: { points: HclSchedulePoint[]; algorithm: HclAlgorithm }) {
  const absolute = points
    .filter((p) => p.time_ref === 'absolute')
    .sort((a, b) => a.offset_minutes - b.offset_minutes)
  const x = (minutes: number) => (minutes / MINUTES_PER_DAY) * CURVE_W
  const yLevel = (level: number) =>
    CURVE_BASE - (level / LEVEL_MAX) * (CURVE_BASE - CURVE_TOP)
  const yCct = (kelvin: number) =>
    CURVE_BASE -
    (Math.min(Math.max(kelvin - CCT_FLOOR_K, 0), CCT_SPAN_K) / CCT_SPAN_K) *
      (CURVE_BASE - CURVE_TOP)

  const stepped = algorithm === 'stepped'
  const polyline = (line: CurveVertex[], y: (value: number) => number) =>
    line.map(([minutes, value]) => `${x(minutes)},${y(value)}`).join(' ')
  const levelLines = curveLines(levelSamples(absolute), stepped)
  const cctLines = curveLines(cctSamples(absolute), stepped)
  const levelDots = absolute.filter((p) => p.level_mode === 'absolute' && p.level != null)
  const astro = points.filter((p) => p.time_ref !== 'absolute')

  return (
    <div class="curve">
      <svg viewBox={`0 0 ${CURVE_W} ${CURVE_H}`} preserveAspectRatio="none" role="img"
        aria-label="Level and colour temperature across the day">
        <line class="grid" x1="0" y1={CURVE_BASE} x2={CURVE_W} y2={CURVE_BASE} />
        <line class="grid" x1="0" y1="70" x2={CURVE_W} y2="70" opacity=".5" />
        <line class="grid" x1="0" y1={CURVE_TOP} x2={CURVE_W} y2={CURVE_TOP} opacity=".5" />
        {[6, 12, 18].map((h) => (
          <line key={h} class="grid" x1={x(h * 60)} y1="6" x2={x(h * 60)} y2="134" opacity=".45" />
        ))}
        {cctLines.map((line, i) => (
          <polyline key={`cct${i}`} class="cct-line" points={polyline(line, yCct)} />
        ))}
        {levelLines.map((line, i) => (
          <polyline key={`lvl${i}`} class="lvl-line" points={polyline(line, yLevel)} />
        ))}
        {levelDots.map((p, i) => (
          <circle key={`dot${i}`} class="lvl-dot" cx={x(p.offset_minutes)} cy={yLevel(p.level ?? 0)} r="3.5" />
        ))}
        {astro.length > 0 && (
          <text class="astro-lab" x="6" y="24">
            + {astro.length} point{astro.length > 1 ? 's' : ''} at sunrise/sunset
          </text>
        )}
        {[0, 6, 12, 18, 24].map((h) => (
          <text key={h} class="gridlab" x={Math.min(x(h * 60) + 2, CURVE_W - 34)} y="146">
            {h * 60 === MINUTES_PER_DAY ? '24:00' : hhmm(h * 60)}
          </text>
        ))}
      </svg>
      <div class="legend">
        <span><i />Level</span>
        <span><i class="cct" />Colour temperature</span>
      </div>
    </div>
  )
}

export function HclScheduleEditor({ id }: { id: string }) {
  const { data, error, reload } = usePoll(
    async () => {
      const [schedule, override] = await Promise.all([
        api.hclSchedule(id),
        api.hclOverride(id),
      ])
      return { schedule, override }
    },
    POLL_MS,
    [id],
  )
  const { edits, isDirty, busy: saving, change, discard, save, leaveBar } = useDraft({
    kind: SCHEDULE,
    what: 'A change to the schedule',
    latest: [data],
    pending: (now) => (data ? fieldPatch(now, formOf(data.schedule)) : now),
    reload,
  })
  const [acting, setActing] = useState(false)
  const [armed, confirmTap] = useConfirmTap<'delete'>()

  if (!data) return <Loaded what="the schedule" data={data} error={error} />
  const busy = saving || acting
  const s = fieldsOnScreen(edits, formOf(data.schedule))
  const problems = problemsOf(s)
  const problem = firstProblem(problems)
  const edit = (patch: Partial<ScheduleForm>) => change((now) => ({ ...now, ...patch }))

  const resume = async () => {
    await mutateBusy(`Schedule ${id}`, setActing, () => api.clearHclOverride(id), reload)
  }

  const write = async (sent: Partial<ScheduleForm>) => {
    try {
      return opCommitted(await trackOp(`Schedule ${id}`, await api.patchHclSchedule(id, schedulePatch(sent))))
    } catch (e) {
      notify(`Schedule ${id}`, 'failed', errorMessage(e))
      return false
    }
  }

  const remove = async () => {
    setActing(true)
    try {
      await api.deleteHclSchedule(id)
      releaseRoute()
      nav('/hcl')
    } catch (e) {
      notify(`Schedule ${id}`, 'failed', errorMessage(e))
      setActing(false)
    }
  }

  return (
    <Loaded what="the schedule" data={data} error={error}>
      <div class="head">
        <h1>Schedule</h1>
        <span class="sid">{id}</span>
        <span class="spacer" />
        <button class={armed ? 'btn sure' : 'btn ghost'} disabled={busy}
          onClick={() => confirmTap('delete', () => void remove())}>{armed ? 'Sure?' : 'Delete'}</button>
        <button class="btn" disabled={busy || !isDirty} onClick={discard}>Cancel</button>
        <button class="btn primary" disabled={busy || !isDirty || problem !== null} title={problem ?? undefined} onClick={() => void save(write)}>Save</button>
      </div>

      <OverrideStrip override={data.override} busy={busy} onResume={() => void resume()} />

      <Card title="Day curve">
        <DayCurve points={s.points} algorithm={s.algorithm} />
      </Card>

      <PointsPanel points={s.points} problem={problems.points} onChange={(points) => edit({ points })} />

      <div class="hcl-grid2">
        <TargetsPanel schedule={id} hasColour={s.points.some((point) => point.color_temperature_kelvin !== null)} targets={s.targets} problem={problems.targets} onChange={(targets) => edit({ targets })} />
        <BehaviourPanel
          schedule={s}
          problems={problems}
          onChange={edit}
        />
      </div>
      {leaveBar}
    </Loaded>
  )
}

function PointsPanel({
  points,
  problem,
  onChange,
}: {
  points: HclSchedulePoint[]
  problem: string | null
  onChange: (points: HclSchedulePoint[]) => void
}) {
  const replace = (index: number, patch: Partial<HclSchedulePoint>) =>
    onChange(points.map((p, i) => (i === index ? { ...p, ...patch } : p)))

  const setMode = (index: number, level_mode: HclLevelMode) =>
    replace(index, {
      level_mode,
      level: level_mode === 'absolute' ? (points[index].level ?? 128) : null,
    })

  return (
    <Card title="Points">
      <table class="hcl-points">
        <thead>
          <tr><th>Time</th><th>Offset</th><th>Level mode</th><th>Level</th><th>CCT</th><th /></tr>
        </thead>
        <tbody>
          {points.map((p, i) => (
            <tr key={i}>
              <td>
                <Select label={`Point ${i + 1}, what its time counts from`} value={p.time_ref} choices={TIME_REFS} pick={(time_ref) => onChange(withTimeRef(points, i, time_ref))} />
              </td>
              <td>
                {p.time_ref === 'absolute' ? (
                  <Clock label={`Point ${i + 1}, time`} value={hhmm(p.offset_minutes)} change={(time) => replace(i, { offset_minutes: minutesAt(time) })} />
                ) : (
                  <NumberText
                    label={`Point ${i + 1}, minutes from ${p.time_ref}`}
                    value={p.offset_minutes}
                    read={typedSunOffset}
                    change={(offset_minutes) => replace(i, { offset_minutes })}
                  />
                )}
              </td>
              <td>
                <Select label={`Point ${i + 1}, level mode`} value={p.level_mode} choices={LEVEL_MODES} pick={(level_mode) => setMode(i, level_mode)} />
              </td>
              <td>
                <NumberText
                  label={`Point ${i + 1}, level`}
                  disabled={p.level_mode !== 'absolute'}
                  value={p.level ?? 0}
                  text={p.level_mode === 'absolute' ? undefined : '—'}
                  read={(raw) => typedNumber(raw, LEVELS)}
                  change={(level) => replace(i, { level })}
                />
              </td>
              <td>
                <NumberText
                  label={`Point ${i + 1}, colour temperature in kelvin`}
                  placeholder="—"
                  value={p.color_temperature_kelvin}
                  read={(raw) => typedOptional(raw, KELVINS)}
                  change={(color_temperature_kelvin) => replace(i, { color_temperature_kelvin })}
                />
              </td>
              <td>
                <button class="btn sm ghost" disabled={points.length <= 1}
                  onClick={() => onChange(points.filter((_, j) => j !== i))}>×</button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div class="panel-foot">
        <button class="btn sm" disabled={points.length >= MAX_POINTS}
          onClick={() => onChange(withPoint(points))}>Add point</button>
        {problem && <div class="req">{problem}</div>}
        <div class="hint">
          <b>last active</b> returns each gear to the brightness its user last set; the curve
          still drives colour. Transition smoothness is a per-device fade time — set it on the
          device card, not here.
        </div>
      </div>
    </Card>
  )
}

function OnlyColourHere({ schedule, takes }: { schedule: string; takes: 'only the colour' | 'nothing' }) {
  const rooms = onlyColourHere(schedule, usePoll(api.rooms, POLL_MS).data?.rooms ?? [])
  if (rooms.length === 0) return null
  return (
    <div class="hint">
      The lamps of{' '}
      {rooms.map(({ id, name }, at) => (
        <span key={id}>
          {at > 0 && (at === rooms.length - 1 ? ' and ' : ', ')}
          <a href={`#/rooms/${id}`}>{name}</a>
        </span>
      ))}{' '}
      take {takes} from this schedule: it neither lights them nor puts them out. Their brightness is in the room, where a light can be set “by HCL”.
    </div>
  )
}

function TargetsPanel({
  schedule,
  hasColour,
  targets,
  problem,
  onChange,
}: {
  schedule: string
  hasColour: boolean
  targets: HclTarget[]
  problem: string | null
  onChange: (targets: HclTarget[]) => void
}) {
  const replace = (index: number, patch: Partial<HclTarget>) =>
    onChange(targets.map((t, i) => (i === index ? { ...t, ...patch } : t)))

  const toggleGroup = (index: number, group: number) => {
    const current = targets[index].group_ids ?? []
    const next = current.includes(group)
      ? current.filter((g) => g !== group)
      : [...current, group].sort((a, b) => a - b)
    replace(index, { group_ids: next })
  }

  return (
    <Card title="Targets">
      <div class="panel-body">
        {targets.map((t, i) => (
          <div class="trow" key={i}>
            <Select
              label={`Target ${i + 1}`}
              value={t.scope}
              choices={SCOPES}
              pick={(scope) => replace(i, { scope, group_ids: scope === 'group' ? (t.group_ids ?? [1]) : undefined })}
            />
            {t.scope === 'group' ? (
              <span class="chips">
                {Array.from({ length: GROUP_COUNT }, (_, g) => (
                  <SelChip key={g} on={(t.group_ids ?? []).includes(g)} onClick={() => toggleGroup(i, g)}>
                    {String(g)}
                  </SelChip>
                ))}
              </span>
            ) : (
              <span class="hint">whole bus</span>
            )}
            <span class="spacer" />
            <button class="btn sm ghost" disabled={targets.length <= 1}
              onClick={() => onChange(targets.filter((_, j) => j !== i))}>×</button>
          </div>
        ))}
        <div class="panel-foot">
          <button class="btn sm" disabled={targets.length >= MAX_TARGETS}
            onClick={() => onChange([...targets, { adapter_id: 0, scope: 'group', group_ids: [1] }])}>
            Add target
          </button>
          {problem && <div class="req">{problem}</div>}
          <div class="hint">Groups and broadcast only — a schedule never addresses a single lamp.</div>
          <OnlyColourHere schedule={schedule} takes={hasColour ? 'only the colour' : 'nothing'} />
        </div>
      </div>
    </Card>
  )
}

function BehaviourPanel({
  schedule,
  problems,
  onChange,
}: {
  schedule: ScheduleForm
  problems: FormProblems
  onChange: (patch: Partial<ScheduleForm>) => void
}) {
  const toggleDay = (day: Weekday) =>
    onChange({
      active_days: schedule.active_days.includes(day)
        ? schedule.active_days.filter((d) => d !== day)
        : WEEKDAYS.filter((d) => d === day || schedule.active_days.includes(d)),
    })

  const { coordinates } = schedule
  const coordinate = (key: keyof Coordinates) => (
    <EditableText cls="num wide" label={key === 'latitude' ? 'Latitude' : 'Longitude'} placeholder={key} inputMode="decimal"
      value={coordinates[key]}
      onCommit={(raw) => onChange({ coordinates: { ...coordinates, [key]: typedCoordinate(raw) } })} />
  )

  return (
    <Card title="Behaviour">
      <div class="panel-body">
        <div class="field">
          <div class="k">Algorithm</div>
          <div class="radio">
            {(['interpolated', 'stepped'] as HclAlgorithm[]).map((a) => (
              <button key={a} class={schedule.algorithm === a ? 'ropt on' : 'ropt'}
                onClick={() => onChange({ algorithm: a })}>
                <div class="rn">{a}</div>
                <div class="rd">{a === 'interpolated' ? 'Ramps between points' : 'Holds each point'}</div>
              </button>
            ))}
          </div>
        </div>
        <div class="field">
          <div class="k">Active days</div>
          <div class="chips">
            {WEEKDAYS.map((d) => (
              <SelChip key={d} on={schedule.active_days.includes(d)} onClick={() => toggleDay(d)}>
                {WEEKDAY_LABEL[d]}
              </SelChip>
            ))}
          </div>
          {problems.days && <div class="req">{problems.days}</div>}
        </div>
        <div class="field">
          <div class="k">Location</div>
          <div class="pair">
            {coordinate('latitude')}
            {coordinate('longitude')}
          </div>
          {problems.location && <div class="req">{problems.location}</div>}
        </div>
      </div>
    </Card>
  )
}
