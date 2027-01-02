import { api } from '../api/client'
import type { RedundancyState as Pair } from '../api/types'
import { Loaded } from '../components/loaded'
import { Notice } from '../components/notice'
import { NumberText } from '../components/number-text'
import { SureButton } from '../components/sure-button'
import { Switch } from '../components/switch'
import { Card, EditableText, FieldRow, useConfirmTap } from '../components/ui'
import { uptime } from '../format'
import { usePoll } from '../hooks'
import { mutate } from '../toast'
import { SHORT_ADDRESSES, typedNumber, typedOptional } from '../typed'
import { SettingsActions, useFieldSettings } from './field-settings'
import { MISSED_PROBES, PROBE_INTERVAL_MS, askedWhom, conflictText, pendingText, refusedText, takeoverWarning } from './redundancy-view'

export function SettingsRedundancy() {
  const { shown: s, error, edit, leaveBar, actions } = useFieldSettings(
    'Redundancy settings',
    api.redundancySettings,
    api.patchRedundancySettings,
  )
  const { data: state, reload: reloadState } = usePoll(api.redundancy)

  const { busy } = actions
  if (!s) return <Loaded what="the redundancy settings" data={s} error={error} />
  const detectMs = s.takeover_after_missed * s.probe_interval_ms + 60

  const switchover = () =>
    void mutate('Switchover', async () => {
      await api.redundancySwitchover()
      reloadState()
    })

  return (
    <Loaded what="the redundancy settings" data={s} error={error}>
      <div class="head">
        <h1>Redundancy</h1>
        <span class="sub">
          A second controller on this segment, silent while the first is alive. The wire
          decides which is which; the network never does.
        </span>
        <SettingsActions {...actions} />
      </div>

      <Card title="Role">
        <FieldRow
          label="Enabled"
          hint="Off: nothing probes, nothing takes over, and this controller behaves exactly as a single controller always has."
        >
          <Switch label="Enabled" disabled={busy} on={s.enabled} onToggle={() => edit({ enabled: !s.enabled })} />
        </FieldRow>
        <FieldRow
          label="This controller is a standby"
          hint="DiiA 351 §5 gives the arbitration algorithm to type B alone. On: this unit asks. Off: it is a primary — dominant, never asks and never stands down of its own accord."
        >
          <Switch label="This controller is a standby"
            disabled={busy}
            on={s.role === 'standby'}
            onToggle={() =>
              edit({ role: s.role === 'standby' ? 'primary' : 'standby' })
            }
          />
        </FieldRow>
      </Card>

      {state && <TakeoverWarning state={state} />}
      {state && <UnsettledChanges state={state} />}

      <Card title="Detection">
        <FieldRow
          label="Probe interval, ms"
          hint="How often a standby asks whether the bus still has an owner. 250–60000. One probe is ~38 ms of wire at the lowest priority, so 250 ms is already about 15 % of the bus. The primary listens for 2 s after a boot unless the API set boot_listen_ms; that wait must span two of these intervals, or both controllers may do one press."
        >
          <NumberText
            label="Probe interval, ms"
            disabled={busy}
            value={s.probe_interval_ms}
            read={(raw) => typedNumber(raw, PROBE_INTERVAL_MS)}
            change={(probe_interval_ms) => edit({ probe_interval_ms })}
          />
        </FieldRow>
        <FieldRow
          label="Take the bus after"
          hint="Consecutive unanswered probes. Never one by default: a missed query is indistinguishable from a NO (102 §3.13 Note 1), so a single lost frame must not move the bus."
        >
          <NumberText
            label="Take the bus after, missed probes"
            disabled={busy}
            value={s.takeover_after_missed}
            read={(raw) => typedNumber(raw, MISSED_PROBES)}
            change={(takeover_after_missed) => edit({ takeover_after_missed })}
          />
        </FieldRow>
        <FieldRow label="Worst-case detection" hint="Misses × interval, plus one exchange.">
          <span class="mono">{(detectMs / 1000).toFixed(2)} s</span>
        </FieldRow>
        <FieldRow
          label="Peer short address"
          hint="The other controller's address among input devices (0–63, empty = none). Needed only for a planned switchover."
        >
          <NumberText
            label="Peer short address"
            disabled={busy}
            value={s.peer_device_short_address}
            placeholder="—"
            read={(raw) => typedOptional(raw, SHORT_ADDRESSES)}
            change={(peer_device_short_address) => edit({ peer_device_short_address })}
          />
        </FieldRow>
        {state && <WhoIsAsked state={state} />}
      </Card>

      <Card title="Configuration pull">
        <FieldRow
          stacked
          label="Peer API address"
          hint="http://host[:port] of the other controller. A standby pulls names, bindings, schedules and rules from it every 30 s. What a person holds over a schedule comes along and lasts until midnight. Empty = no pull, and the standby owns an installation it knows nothing about."
        >
          <EditableText
            cls="txt code"
            label="Peer API address"
            disabled={busy}
            value={s.peer_url}
            placeholder="http://192.168.1.11"
            onCommit={(raw: string) => edit({ peer_url: raw.trim() })}
          />
        </FieldRow>
        <FieldRow
          label="Direction"
          hint="A passive unit pulls from the active one. What a standby changed while it drove the bus goes the other way: the returned primary takes it, unless it has changed the same settings itself."
        >
          <span class="hint">Passive pulls from the active one.</span>
        </FieldRow>
      </Card>

      {state && <RedundancyState state={state} onSwitchover={switchover} busy={busy} />}
      {leaveBar}
    </Loaded>
  )
}

function TakeoverWarning({ state }: { state: Pair }) {
  const warning = takeoverWarning(state.takeover_blocked_by, state.armed_buttons, state.controllers_group)
  if (warning === null) return null
  return (
    <Notice tone="warning" title="The standby will not take over.">
      {warning}
    </Notice>
  )
}

function UnsettledChanges({ state }: { state: Pair }) {
  const pending = pendingText(state.replication)
  const refused = refusedText(state.replication)
  const conflict = conflictText(state.replication)
  return (
    <>
      {pending && (
        <Notice tone="warning" title="Not on the other controller yet.">
          {pending}
        </Notice>
      )}
      {refused && (
        <Notice tone="warning" title="Changes of the other controller are waiting.">
          {refused}
        </Notice>
      )}
      {conflict && (
        <Notice tone="warning" title="A change was not kept.">
          {conflict}
        </Notice>
      )}
    </>
  )
}

function WhoIsAsked({ state }: { state: Pair }) {
  const asks = state.enabled && state.role === 'standby'
  const { who, hint, answer } = askedWhom(asks, state.controllers_group, state.controllers_group_confirmed)
  return (
    <FieldRow label="Who is asked" hint={hint}>
      <span class="mono">{who}</span>
      {answer && <span class={answer === 'has answered' ? 'chip ok' : 'chip'}>{answer}</span>}
    </FieldRow>
  )
}

function RedundancyState({
  state,
  onSwitchover,
  busy,
}: {
  state: Pair
  onSwitchover: () => void
  busy: boolean
}) {
  const [armed, tap] = useConfirmTap<'switchover'>()
  return (
    <>
      <Card title="Now">
        <FieldRow label="Driving the bus" hint="103 §9.9.1 applicationActive.">
          <span class={state.active ? 'chip ok' : 'chip'}>{state.active ? 'yes' : 'no'}</span>
        </FieldRow>
        <FieldRow
          label="Answering probes"
          hint="Whether this controller would answer a peer's probe right now. False on a healthy standby — and false on a primary whose watched workers stopped turning, which is the liveness lease, visible."
        >
          <span class={state.answering ? 'chip ok' : 'chip'}>
            {state.answering ? 'yes' : 'no'}
          </span>
        </FieldRow>
        <FieldRow label="Lease left" hint="Renewed once a second while the watched workers turn, in both roles. Once it lapses the controller reports an application controller error (103 §9.15).">
          <span class="mono">{state.lease_remaining_ms} ms</span>
        </FieldRow>
        <FieldRow
          label="Held quiet by another controller"
          hint="103 §9.9.3 quiescent mode: while another controller holds it, no forward frame of ours leaves, the probe included. It ends with STOP, or on its own 15 min after the last START."
        >
          <span class="mono">
            {state.quiescent_remaining_ms === null
              ? 'no'
              : `${uptime(state.quiescent_remaining_ms)} left`}
          </span>
        </FieldRow>
        <FieldRow label="Probes" hint="Answered / unanswered since boot.">
          <span class="mono">
            {state.probes.owned} owned · {state.probes.unowned} unowned
          </span>
        </FieldRow>
        <FieldRow
          label="Pulled from the peer"
          hint="Slices written locally / passes that could not reach the peer. An unreachable peer never moves the role: the arbitration worker reads no network state at all."
        >
          <span class="mono">
            {state.replication.pulled} pulled · {state.replication.peer_unreachable} unreachable
          </span>
        </FieldRow>
        <FieldRow
          label="Hand the bus to the peer"
          hint="Enables the peer, then stands this one down. The lights do not move. Only the controller holding the bus can give it away — 103 §9.9.1 leaves a passive one no legal way to take it."
        >
          <SureButton
            word="Switch over"
            removes={false}
            sure={armed !== null}
            disabled={busy || !state.active}
            tap={() => tap('switchover', onSwitchover)}
          />
        </FieldRow>
      </Card>

      <Card title="Changes of hands">
        {state.transitions.length === 0 ? (
          <p class="hint">Nothing yet. A failover that happens leaves a row here.</p>
        ) : (
          <div class="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Became</th>
                  <th>Why</th>
                  <th>Took</th>
                  <th>Missed</th>
                </tr>
              </thead>
              <tbody>
                {state.transitions.map((t) => (
                  <tr key={`${t.detected_at_ms}-${t.reason}`}>
                    <td>{t.now_active ? 'active' : 'standby'}</td>
                    <td class="mono">{t.reason}</td>
                    <td class="mono">{t.took_ms} ms</td>
                    <td class="mono">{t.missed_probes}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      {!state.enabled && (
        <Notice tone="warning">
          Redundancy is off: nothing probes and nothing takes over. Everything above is
          configuration for when it is on.
        </Notice>
      )}
    </>
  )
}
