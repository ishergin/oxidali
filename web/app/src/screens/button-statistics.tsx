import { useEffect } from 'preact/hooks'

import { api } from '../api/client'
import type { ButtonStatistics } from '../api/types'
import { Card } from '../components/ui'
import { ADAPTER, ago, uptime } from '../format'
import { useLive } from '../hooks'
import { runOp } from '../toast'
import { type CountGroup, countGroups, countText, countedMs, noCounters } from './button-statistics-view'
import { BUTTON_TYPES } from './button-view'
import { Row } from './input-rows'

function CountCard({ group }: { group: CountGroup }) {
  return (
    <Card title={group.title}>
      {group.rows.map((row) => (
        <Row key={row.name} controls k={row.name} hint={row.hint}>
          <span class="mono">{countText(row.value)}</span>
        </Row>
      ))}
      {group.rows.map((row) => row.meaning && (
        <div key={row.name} class="hintbox">
          {row.name}: {row.meaning}
        </div>
      ))}
    </Card>
  )
}

function ReadingCard({ read, silent, again }: { read: ButtonStatistics | null; silent: boolean; again: () => void }) {
  const counted = read && countedMs(read)
  const absence = noCounters(read)
  return (
    <Card title="Reading">
      {absence !== null && <div class="empty">{absence}</div>}
      {counted !== null && (
        <Row controls k="Counted for" hint="Since the button last started. A power cut longer than its own reserve starts every counter from zero.">
          <span class="mono">{uptime(counted)}</span>
        </Row>
      )}
      <div class="foot">
        <span>{read?.read_at_ms ? `Read from the button ${ago(read.read_at_ms)}` : 'Never read'}</span>
        <span class="spacer" />
        <button
          class="btn sm"
          disabled={silent}
          title={silent ? 'The button does not answer' : 'Read the counters from the button again; it takes several seconds'}
          onClick={again}
        >
          Read again
        </button>
      </div>
    </Card>
  )
}

export function ButtonStatisticsTab({ short, silent }: { short: number; silent: boolean }) {
  const { data, reload } = useLive(() => api.buttonStatistics(ADAPTER, short), ['input'], {
    deps: [short],
    onEvent: (event) => !BUTTON_TYPES.has(event.type),
  })
  useEffect(() => void api.refreshButtonStatistics(ADAPTER, short).catch(() => undefined), [short])
  const again = () =>
    void runOp('button counters', () => api.refreshButtonStatistics(ADAPTER, short)).then(reload)
  const [controller, presses, line, traffic] = data?.counters ? countGroups(data.counters) : []
  return (
    <div class="cols">
      <div class="stack">
        <ReadingCard read={data ?? null} silent={silent} again={again} />
        {controller && <CountCard group={controller} />}
        {presses && <CountCard group={presses} />}
      </div>
      <div class="stack">
        {line && <CountCard group={line} />}
        {traffic && <CountCard group={traffic} />}
      </div>
    </div>
  )
}
