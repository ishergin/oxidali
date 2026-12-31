import type { Diagnostics } from '../api/types'
import { PERMILLE_FULL } from '../format'
import { absorbBusLoadSample, busLoadMeasured, createBusLoadHistory } from './bus-load-history'
import type { BusLoadSample } from './bus-load-history'
import { linePoints, LoadArea, LoadStrip, STRIP_BASE, stripPlaces } from './load-strip'

export { busLoadMeasured } from './bus-load-history'

const TICK_MIN = 10
const TICK_STEP = 4
const TICK_MAX = 20

const history = createBusLoadHistory()

function Collisions({ ring }: { ring: BusLoadSample[] }) {
  const places = stripPlaces(ring, () => 0)
  return (
    <>
      {ring.map((sample, i) => {
        if (sample.collisions === 0) return null
        const x = places[i].x.toFixed(1)
        const height = Math.min(TICK_MIN + TICK_STEP * (sample.collisions - 1), TICK_MAX)
        return <line class="coll" x1={x} y1={STRIP_BASE} x2={x} y2={STRIP_BASE - height} key={sample.uptimeMs} />
      })}
    </>
  )
}

function Legend() {
  return (
    <>
      <span>
        <i />
        load
      </span>
      <span>
        <i class="own" />
        our share
      </span>
      <span>
        <i class="coll" />
        collision
      </span>
    </>
  )
}

export function BusLoadChart({ diag }: { diag: Diagnostics }) {
  absorbBusLoadSample(history, diag)
  const ring = history.ring
  return (
    <LoadStrip
      title="Bus load"
      legend={<Legend />}
      description="Bus load over the last five minutes"
      top="100%"
      middle="50%"
      samples={ring.length}
      unmeasured={busLoadMeasured(diag) ? null : 'not measured — the PHY has booked no tick yet'}
    >
      {() => (
        <>
          <LoadArea places={stripPlaces(ring, (s) => s.load / PERMILLE_FULL)} />
          <polyline class="own" points={linePoints(stripPlaces(ring, (s) => s.own / PERMILLE_FULL))} />
          <Collisions ring={ring} />
        </>
      )}
    </LoadStrip>
  )
}
