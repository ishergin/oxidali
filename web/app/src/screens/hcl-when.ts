import type { ControllerTime, HclSchedule, HclSchedulePoint, HclTimeRef, Weekday } from '../api/types.js'
import { clampInt } from '../format.js'

export const MINUTES_PER_DAY = 1440
const MINUTES_PER_HOUR = 60
const MS_PER_MINUTE = 60_000

export const WEEKDAYS: Weekday[] = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun']
export const WEEKDAY_LABEL: Record<Weekday, string> = {
  mon: 'Mo', tue: 'Tu', wed: 'We', thu: 'Th', fri: 'Fr', sat: 'Sa', sun: 'Su',
}
const WEEKDAY_OF_THE_EPOCH = WEEKDAYS.indexOf('thu')

export function hhmm(minutes: number): string {
  const m = ((minutes % MINUTES_PER_DAY) + MINUTES_PER_DAY) % MINUTES_PER_DAY
  const two = (n: number) => String(n).padStart(2, '0')
  return `${two(Math.floor(m / MINUTES_PER_HOUR))}:${two(m % MINUTES_PER_HOUR)}`
}

export function parseHhmm(raw: string, fallback: number): number {
  const m = raw.match(/^(\d{1,2}):?(\d{2})$/)
  if (!m) return clampInt(raw, 0, MINUTES_PER_DAY - 1, fallback)
  const minutes = Number(m[1]) * MINUTES_PER_HOUR + Number(m[2])
  return minutes >= 0 && minutes < MINUTES_PER_DAY ? minutes : fallback
}

export function timeText({ time_ref, offset_minutes }: { time_ref: HclTimeRef; offset_minutes: number }): string {
  if (time_ref === 'absolute') return hhmm(offset_minutes)
  return `${time_ref} ${offset_minutes >= 0 ? '+' : '−'}${Math.abs(offset_minutes)}`
}

export function describePoint(p: HclSchedulePoint): string {
  const level =
    p.level_mode === 'absolute' ? String(p.level ?? 0)
      : p.level_mode === 'last_active' ? 'last active'
      : null
  const cct = p.color_temperature_kelvin != null ? `${p.color_temperature_kelvin} K` : null
  return [timeText(p), level, cct].filter(Boolean).join(' · ')
}

export interface LocalNow {
  minutes: number
  weekday: number
}

export function localNow({ synced, unix_ms, utc_offset_minutes }: Pick<ControllerTime, 'synced' | 'unix_ms' | 'utc_offset_minutes'>): LocalNow | null {
  if (!synced || unix_ms === null || utc_offset_minutes === null) return null
  const local = Math.floor(unix_ms / MS_PER_MINUTE) + utc_offset_minutes
  const day = Math.floor(local / MINUTES_PER_DAY)
  return { minutes: local - day * MINUTES_PER_DAY, weekday: (day + WEEKDAY_OF_THE_EPOCH) % WEEKDAYS.length }
}

type Days = Pick<HclSchedule, 'points' | 'active_days'>

function daysAhead({ active_days }: Days, now: LocalNow): number[] {
  const week = Array.from({ length: WEEKDAYS.length + 1 }, (_, ahead) => ahead)
  return week.filter((ahead) => active_days.includes(WEEKDAYS[(now.weekday + ahead) % WEEKDAYS.length]))
}

function nextByTheClock(schedule: Days, now: LocalNow): { point: HclSchedulePoint; ahead: number } | null {
  const byTime = schedule.points.filter((p) => p.time_ref === 'absolute').sort((a, b) => a.offset_minutes - b.offset_minutes)
  for (const ahead of daysAhead(schedule, now)) {
    const point = byTime.find((p) => ahead > 0 || p.offset_minutes > now.minutes)
    if (point) return { point, ahead }
  }
  return null
}

const onDay = (now: LocalNow, ahead: number, text: string) =>
  ahead === 0 ? text : `${WEEKDAY_LABEL[WEEKDAYS[(now.weekday + ahead) % WEEKDAYS.length]]} ${text}`

export function nextPointText(schedule: Days, now: LocalNow | null): string | null {
  if (now === null) return null
  const bySun = schedule.points.filter((p) => p.time_ref !== 'absolute')
  const clock = nextByTheClock(schedule, now)
  const sunTimes = bySun.map(timeText).join(' or ')
  if (clock) {
    const text = onDay(now, clock.ahead, describePoint(clock.point))
    return bySun.length > 0 ? `${text}, or ${sunTimes} if earlier` : text
  }
  const [ahead] = daysAhead(schedule, now)
  if (bySun.length === 0 || ahead === undefined) return null
  return onDay(now, ahead, bySun.length === 1 ? describePoint(bySun[0]) : sunTimes)
}
