import type { MasterSwitch, Room } from '../api/types'
import type { Lights } from './key-names'
import { masterCalled } from './key-view'
import { type Lane, type MasterDraft, type Run, laneSays, lastsSays, pauseSays, placeKey, placeName, runOn, runOut, spanOf, stepsOf, ticksOf } from './masters-view'

const WHOLE = 100

const at = (ms: number, span: number) => `${Math.min((ms / span) * WHOLE, WHOLE)}%`

function LaneLine({ lane, span, lights }: { lane: Lane; span: number; lights: Lights }) {
  const { bars, says } = lane
  const { target, part } = lane.step
  return (
    <>
      <span class="lname">
        {placeName(target, lights.names)}
        {part !== null && <span class="rowhint">{masterCalled(part, lights.names)}</span>}
      </span>
      <span class="lane">
        {bars.map(({ from_ms, to_ms, isNightLight }) => (
          <i
            key={from_ms}
            class={says === null ? (isNightLight ? 'nl' : undefined) : 'idle'}
            style={{ left: at(from_ms, span), width: at((to_ms ?? span) - from_ms, span) }}
          />
        ))}
        <span class={says === null ? 'vh' : 'lsays'}>{laneSays(lane)}</span>
      </span>
    </>
  )
}

function RunChart({ title, run, span, lights }: { title: string; run: Run; span: number; lights: Lights }) {
  return (
    <figure class="run" aria-label={`${title}, ${lastsSays(run.lasts_ms)}`}>
      <figcaption>
        <b>{title}</b>, {lastsSays(run.lasts_ms)}
      </figcaption>
      <div class="lanes">
        <span />
        <span class="ticks" aria-hidden="true">
          {ticksOf(span).map((ms) => (
            <span key={ms} style={{ left: at(ms, span) }}>
              {pauseSays(ms) || '0'}
            </span>
          ))}
        </span>
        {run.lanes.map((lane) => (
          <LaneLine key={placeKey(lane.step.target)} lane={lane} span={span} lights={lights} />
        ))}
      </div>
    </figure>
  )
}

export function MasterRun({ draft, masters, rooms, lights }: { draft: MasterDraft; masters: readonly MasterSwitch[]; rooms: readonly Room[]; lights: Lights }) {
  const steps = stepsOf(draft, masters)
  const [out, on] = [runOut(steps, rooms), runOn(steps, rooms)]
  const span = spanOf([out, on])
  return (
    <section class="card">
      <header>
        <h3>How it runs</h3>
        <span class="spacer" />
        <span class="rowhint">what is dark already, or lit already, is skipped together with its pause</span>
      </header>
      <div class="runs">
        <RunChart title="Switching off" run={out} span={span} lights={lights} />
        <RunChart title="Switching on" run={on} span={span} lights={lights} />
      </div>
    </section>
  )
}
