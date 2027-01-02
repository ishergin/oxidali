import type { ComponentChildren } from 'preact'

import { api } from '../api/client'
import type { ButtonStatistics, InputButton } from '../api/types'
import { Notice } from '../components/notice'
import { Card } from '../components/ui'
import { ADAPTER, uptime } from '../format'
import { useLive } from '../hooks'
import { ReadFoot, useButtonReading } from './button-reading'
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
        <Notice key={row.name} tone="note">
          {row.name}: {row.meaning}
        </Notice>
      ))}
    </Card>
  )
}

function ReadingCard({ read, error, children }: { read: ButtonStatistics | null; error: string | null; children: ComponentChildren }) {
  const counted = read && countedMs(read)
  const absence = noCounters(read, error)
  return (
    <Card title="Reading">
      {absence !== null && <div class="empty">{absence}</div>}
      {counted !== null && (
        <Row controls k="Counted for" hint="Since the button last started. A power cut longer than its own reserve starts every counter from zero.">
          <span class="mono">{uptime(counted)}</span>
        </Row>
      )}
      {children}
    </Card>
  )
}

export function ButtonStatisticsTab({ short, button }: { short: number; button: InputButton | undefined }) {
  const { data, error, reload } = useLive(() => api.buttonStatistics(ADAPTER, short), ['input'], {
    deps: [short],
    onEvent: (event) => !BUTTON_TYPES.has(event.type),
  })
  const asked = useButtonReading(short, button, () => api.refreshButtonStatistics(ADAPTER, short), reload)
  const [controller, presses, line, traffic] = data?.counters ? countGroups(data.counters) : []
  return (
    <div class="cols">
      <div class="stack">
        <ReadingCard read={data ?? null} error={error}>
          <ReadFoot
            readAt={data?.read_at_ms ?? null}
            button={button}
            title="Read the counters from the button again; it takes several seconds"
            {...asked}
          />
        </ReadingCard>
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
