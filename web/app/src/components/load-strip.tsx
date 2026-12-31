import type { ComponentChildren } from 'preact'
import { STRIP_WINDOW_MS, type StripSample } from './strip-history'

const W = 720
const H = 120
const TOP = 8
const BASE = 104
const MINUTE_GRID = 5

export const STRIP_WIDTH = W
export const STRIP_BASE = BASE

export type StripPlace = { x: number; y: number }

export function stripY(share: number): number {
  return BASE - Math.min(share, 1) * (BASE - TOP)
}

export function stripPlaces<S extends StripSample>(ring: readonly S[], shareOf: (sample: S) => number): StripPlace[] {
  const now = ring[ring.length - 1].uptimeMs
  return ring.map((sample) => ({
    x: W * (1 - (now - sample.uptimeMs) / STRIP_WINDOW_MS),
    y: stripY(shareOf(sample)),
  }))
}

export function linePoints(places: readonly StripPlace[]): string {
  return places.map((p) => `${p.x.toFixed(1)},${p.y.toFixed(1)}`).join(' ')
}

export function LoadArea({ places }: { places: readonly StripPlace[] }) {
  const [from, to] = [places[0].x.toFixed(1), places[places.length - 1].x.toFixed(1)]
  const points = linePoints(places)
  return (
    <>
      <path class="area" d={`M${from},${BASE} L${points.replaceAll(' ', ' L')} L${to},${BASE} Z`} />
      <polyline class="line" points={points} />
    </>
  )
}

function Grid({ top, middle }: { top: string; middle: string }) {
  const rows = [TOP, (TOP + BASE) / 2, BASE]
  const cols = Array.from({ length: MINUTE_GRID - 1 }, (_, i) => (W * (i + 1)) / MINUTE_GRID)
  return (
    <>
      {rows.map((y) => (
        <line class="gl" x1={0} y1={y} x2={W} y2={y} key={`r${y}`} />
      ))}
      {cols.map((x) => (
        <line class="gl" x1={x} y1={TOP} x2={x} y2={BASE} key={`c${x}`} />
      ))}
      <text class="glab" x={4} y={TOP + 10}>
        {top}
      </text>
      <text class="glab" x={4} y={(TOP + BASE) / 2 + 10}>
        {middle}
      </text>
      <text class="glab" x={2} y={H - 4}>
        −5 min
      </text>
      <text class="glab" x={W - 26} y={H - 4}>
        now
      </text>
    </>
  )
}

export function LoadStrip({
  title,
  legend,
  description,
  top,
  middle,
  samples,
  unmeasured,
  children,
}: {
  title: string
  legend: ComponentChildren
  description: string
  top: string
  middle: string
  samples: number
  unmeasured: string | null
  children: () => ComponentChildren
}) {
  return (
    <div class="busload">
      <div class="hd">
        <span class="t">{title} · last 5 min</span>
        <span class="legend">{legend}</span>
      </div>
      {samples < 2 ? (
        <div class="empty">
          {unmeasured ?? `collecting — ${samples} sample so far, the next arrives with the next snapshot`}
        </div>
      ) : (
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={description}>
          <Grid top={top} middle={middle} />
          {children()}
        </svg>
      )}
    </div>
  )
}
