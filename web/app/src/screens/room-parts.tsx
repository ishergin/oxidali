import type { ComponentChildren, Ref } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'

import { ApiError, controllerRole } from '../api/client'
import type { Room, RoomList, RoomRowRead } from '../api/types'
import { LEVEL_MAX, lightShare } from '../format'
import { errorMessage } from '../toast'
import { StandbyBanner, usePeerUrl } from './cluster-shared'
import { Num, useTyped } from './key-fields'
import type { Lights } from './key-names'
import { type KeyNames, targetName } from './key-view'
import { type Column, DIAGNOSTICS, START_LEVEL, badgeOf, pauseOf, pauseText, refusal, refusedBy, rowNotes } from './rooms-view'

export const useStandby = () => controllerRole.value === 'standby'

export function whyRefused(e: unknown, room: Room | null, rooms: readonly Room[], names: KeyNames): string {
  if (!(e instanceof ApiError)) return errorMessage(e)
  return refusal(e.body, room, rooms, names) ?? refusedBy(e.code) ?? errorMessage(e)
}

export const InForce = ({ title }: { title: string }) => (
  <span class="now" data-c={title}>
    now
  </span>
)

export function LevelField({
  label,
  level,
  least,
  set,
  slider,
  unit = lightShare(level),
}: {
  label: string
  level: number
  least: number
  set: (level: number) => void
  slider?: Ref<HTMLInputElement>
  unit?: string
}) {
  return (
    <>
      <input
        type="range"
        class="slider mini"
        min={least}
        max={LEVEL_MAX}
        value={level}
        ref={slider}
        aria-label={label}
        style={`--pct:${(level / LEVEL_MAX) * 100}%`}
        onInput={(e) => set(Number(e.currentTarget.value))}
      />
      <Num label={`${label}, ${least} to ${LEVEL_MAX}`} value={level} min={least} max={LEVEL_MAX} change={set} />
      <span class="unit">{unit}</span>
    </>
  )
}

export function LevelCell({
  light,
  column,
  value,
  held,
  disabled,
  change,
}: {
  light: string
  column: Column
  value: number | null
  held: number | null | undefined
  disabled: boolean
  change: (level: number | null) => void
}) {
  const label = `${light}, ${column}`
  const draft = held !== undefined && held !== value
  const [inHand, take] = useState(false)
  const slider = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (inHand && document.activeElement === document.body) slider.current?.focus()
  }, [inHand])
  if (value === null && !inHand) {
    const start = () => {
      take(true)
      change(held ?? START_LEVEL[column])
    }
    return (
      <button class={`off0${draft ? ' draft' : ''}`} disabled={disabled} aria-label={`${label}: stays off, change`} onClick={start}>
        stays off
      </button>
    )
  }
  const level = value ?? 0
  const set = (next: number) => {
    take(true)
    change(next === 0 ? null : next)
  }
  return (
    <fieldset
      class={`roomlvl${draft ? ' draft' : ''}`}
      disabled={disabled}
      onFocusIn={() => take(true)}
      onFocusOut={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) take(false)
      }}
    >
      <LevelField label={label} level={level} least={0} set={set} slider={slider} unit={value === null ? 'off' : undefined} />
    </fieldset>
  )
}

function lampClass(lit: boolean | null): string {
  if (lit === null) return 'lamp'
  return lit ? 'lamp on' : 'lamp off'
}

export function LightName({ row, rooms, lights }: { row: RoomRowRead; rooms: readonly Room[]; lights: Lights }) {
  const lit = lights.isLit(row.target)
  const name = targetName(row.target, lights.names)
  const badge = badgeOf(row.target)
  return (
    <>
      <span class={lampClass(lit)}>
        {name}
        {lit !== null && <span class="vh">{lit ? ', on' : ', off'}</span>}
      </span>{' '}
      {badge && badge !== name && <span class="badge">{badge}</span>}
      {row.nightlight && <span class="rowhint">nightlight</span>}
      {rowNotes(row, rooms, lights.names).map((note) => (
        <span class="rowhint warn" key={note}>
          {note}
        </span>
      ))}
      {lit === null && !row.missing && row.target.scope !== 'cluster_channel' && <span class="rowhint">state not heard yet</span>}
    </>
  )
}

export function Pause({ label, value, placeholder, disabled, change }: { label: string; value: number | null; placeholder?: string; disabled?: boolean; change: (ms: number | null) => void }) {
  const typed = useTyped(pauseText(value), (raw) => {
    const ms = pauseOf(raw)
    if (ms !== undefined) change(ms)
  })
  return (
    <input
      class="num"
      inputMode="decimal"
      aria-label={label}
      placeholder={placeholder}
      disabled={disabled}
      {...typed}
    />
  )
}

const TABS = [
  ['rooms', 'Rooms'],
  ['master-switches', 'Master switches'],
] as const

export function RoomTabs({ active }: { active: (typeof TABS)[number][0] }) {
  return (
    <>
      <nav class="ptabs" aria-label="Rooms and master switches">
        {TABS.map(([tab, title]) => (
          <a key={tab} class={`ptab${tab === active ? ' active' : ''}`} href={`#/${tab}`} aria-current={tab === active ? 'page' : undefined}>
            {title}
          </a>
        ))}
      </nav>
      <div class="ptabline" />
    </>
  )
}

export function ShowHeld({ show }: { show: () => void }) {
  return (
    <button class="btn sm ghost" onClick={show}>
      Show what the controller holds
    </button>
  )
}

export function Strip({ title, error, children }: { title: string; error?: boolean; children: ComponentChildren }) {
  return (
    <div class={`roomstrip${error ? ' err' : ''}`} role={error ? 'alert' : undefined}>
      <b>{title}</b>
      {children}
    </div>
  )
}

export function TableNotes({ list, standby }: { list: Pick<RoomList, 'diagnostic'> | null; standby: boolean }) {
  const peer = usePeerUrl(standby)
  const trouble = list?.diagnostic ? DIAGNOSTICS[list.diagnostic] : null
  return (
    <>
      {standby && <StandbyBanner peerUrl={peer}>This controller is the standby and copies the rooms from the other one.</StandbyBanner>}
      {trouble && (
        <Strip title={trouble[0]} error>
          <span>{trouble[1]}</span>
        </Strip>
      )}
    </>
  )
}
