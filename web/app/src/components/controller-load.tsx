import type { StatsController } from '../api/types'
import { internalIsTight, kib, mib, percentOf, PERMILLE_FULL } from '../format'
import {
  absorbControllerSample,
  createControllerLoadHistory,
  MIB,
  psramFreeBytes,
  scaleTopBytes,
} from './controller-load-history'
import { linePoints, LoadArea, LoadStrip, STRIP_WIDTH, stripPlaces, stripY } from './load-strip'
import { Card } from './ui'

const history = createControllerLoadHistory()

function ProcessorStrip({ cpu }: { cpu: StatsController['cpu'] }) {
  const ring = history.processor.ring
  const legend = cpu && (
    <>
      <span>
        <i />
        core 0 <b>{percentOf(cpu.core0_permille)}%</b>
      </span>
      <span>
        <i class="peer" />
        core 1 <b>{percentOf(cpu.core1_permille)}%</b>
      </span>
    </>
  )
  return (
    <LoadStrip
      title="Processor load"
      legend={legend}
      description="Load of each processor core over the last five minutes"
      top="100%"
      middle="50%"
      samples={ring.length}
      unmeasured={cpu ? null : 'not measured yet — the first reading comes two seconds after a start'}
    >
      {() => (
        <>
          <LoadArea places={stripPlaces(ring, (s) => s.core0 / PERMILLE_FULL)} />
          <polyline class="peer" points={linePoints(stripPlaces(ring, (s) => s.core1 / PERMILLE_FULL))} />
        </>
      )}
    </LoadStrip>
  )
}

function KibFigure({ label, bytes }: { label: string; bytes: number }) {
  return (
    <>
      {label} <b class={internalIsTight(bytes) ? 'warn' : undefined}>{kib(bytes)}</b> KiB
    </>
  )
}

function InternalStrip({ free, lowest, total }: { free: number; lowest: number; total: number }) {
  const ring = history.internal.ring
  const floor = stripY(lowest / total)
  const legend = (
    <>
      <span>
        <i />
        <KibFigure label="free" bytes={free} />
      </span>
      <span>
        <i class="floor" />
        <KibFigure label="lowest since boot" bytes={lowest} />
      </span>
    </>
  )
  return (
    <LoadStrip
      title="Internal SRAM free"
      legend={legend}
      description="Free internal SRAM over the last five minutes"
      top={`${kib(total)} KiB`}
      middle={`${kib(total / 2)} KiB`}
      samples={ring.length}
      unmeasured={null}
    >
      {() => (
        <>
          <LoadArea places={stripPlaces(ring, (s) => s.freeBytes / total)} />
          <line class="floor" x1={0} y1={floor} x2={STRIP_WIDTH} y2={floor} />
        </>
      )}
    </LoadStrip>
  )
}

function PsramStrip({ free }: { free: number }) {
  const ring = history.psram.ring
  const top = scaleTopBytes(ring)
  const legend = (
    <span>
      <i />
      free <b>{mib(free)}</b> MiB
    </span>
  )
  return (
    <LoadStrip
      title="PSRAM free"
      legend={legend}
      description="Free PSRAM over the last five minutes"
      top={`${top / MIB} MiB`}
      middle={`${top / 2 / MIB} MiB`}
      samples={ring.length}
      unmeasured={null}
    >
      {() => <LoadArea places={stripPlaces(ring, (s) => s.freeBytes / top)} />}
    </LoadStrip>
  )
}

export function ControllerLoadCard({ c }: { c: StatsController }) {
  absorbControllerSample(history, c)
  const psram = psramFreeBytes(c)
  if (c.cpu === null && c.internal_free_bytes === null) return null
  return (
    <Card
      title="Processor and memory"
      action={
        <a class="act" href="#/stats" style="text-decoration:none">
          Stats →
        </a>
      }
    >
      <ProcessorStrip cpu={c.cpu} />
      {c.internal_free_bytes !== null && c.internal_min_free_bytes !== null && c.internal_total_bytes ? (
        <InternalStrip free={c.internal_free_bytes} lowest={c.internal_min_free_bytes} total={c.internal_total_bytes} />
      ) : null}
      {psram !== null && <PsramStrip free={psram} />}
    </Card>
  )
}
