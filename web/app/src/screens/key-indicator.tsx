import type { ComponentChildren } from 'preact'
import { useState } from 'preact/hooks'

import { api } from '../api/client'
import type { KeyIndicator, KeyIndicatorBody, KeyRow } from '../api/types'
import { Notice } from '../components/notice'
import { Chips } from '../components/chips'
import { Select } from '../components/select'
import { Card, FieldRow } from '../components/ui'
import { ADAPTER } from '../format'
import { RECONCILE_MS, usePoll } from '../hooks'
import { mutateBusy } from '../toast'
import { LampName } from './button-keys'
import { nodesTakingPart } from './cluster-records'
import { stored } from './key-editor'
import {
  EVERY_LAMP,
  INDICATOR_GESTURES,
  INDICATOR_MODES,
  NOT_SHARED,
  ONLY_THIS_KEY,
  PRESS,
  SHARED,
  bodyFor,
  bothLightIt,
  channelAmong,
  followed,
  gestureWithLamps,
  lampsOf,
  lightHint,
  rulesOnTheIndicator,
  shareChoices,
  shownText,
  silentText,
} from './key-indicator-view'
import type { Lights } from './key-names'
import { rowOf } from './key-view'

export function IndicatorBar({ lit }: { lit: boolean | null }) {
  return (
    <span class={`led${lit ? ' lit' : ''}`}>
      <span class="vh">, indicator {shownText(lit)}</span>
    </span>
  )
}

function Lost({ children }: { children: ComponentChildren }) {
  return <Notice tone="note">{children}</Notice>
}

function SilentNodes({ channel }: { channel: number }) {
  const { data } = usePoll(() => api.clusterRecord('channel', channel), undefined, [channel])
  const silent = data ? nodesTakingPart(channel, data.parts).filter((node) => node.silent) : []
  const text = silentText(silent.map(({ node }) => node))
  return text && <Lost>{text}</Lost>
}

function RulesToo({ short, instance }: { short: number; instance: number }) {
  const { data } = usePoll(() => api.rulesJson(), RECONCILE_MS)
  const text = bothLightIt(rulesOnTheIndicator(data?.rules?.rules ?? [], { adapter: ADAPTER, short, instance }))
  return text && <Lost>{text}</Lost>
}

function LitWhileOn({ row, lights }: { row: KeyRow | undefined; lights: Lights }) {
  const lamps = followed(row?.action)
  const channel = channelAmong(lamps)
  if (lamps.length === 0) return <Lost>This gesture has no lamps any more, so the indicator stays dark.</Lost>
  return (
    <>
      <FieldRow label="Lit while on" hint={lightHint(row)}>
        {lamps.map((lamp) =>
          lamp === EVERY_LAMP ? <span key={lamp}>all lamps</span> : <LampName key={JSON.stringify(lamp)} target={lamp} lights={lights} />,
        )}
      </FieldRow>
      {channel !== null && <SilentNodes channel={channel} />}
    </>
  )
}

function SharedThrough({ channel, lights, pick }: { channel: number | undefined; lights: Lights; pick: (channel: number | undefined) => void }) {
  return (
    <FieldRow label="Shared through" hint={channel === undefined ? NOT_SHARED : SHARED}>
      <Select
        label="Shared through"
        value={channel === undefined ? ONLY_THIS_KEY : String(channel)}
        choices={shareChoices(lights.switches, channel)}
        pick={(choice) => pick(choice === ONLY_THIS_KEY ? undefined : Number(choice))}
      />
    </FieldRow>
  )
}

function NotFitted({ settings }: { settings: ComponentChildren }) {
  return <Lost>This button has no indicator LEDs. If the board has them, turn them on in {settings}.</Lost>
}

export interface IndicatorPlace {
  short: number
  instance: number
}

export function IndicatorCard({
  place: { short, instance },
  title,
  held,
  rows,
  fitted,
  locked,
  lights,
  reload,
}: {
  place: IndicatorPlace
  title: string
  held: KeyIndicator | undefined
  rows: readonly KeyRow[]
  fitted: boolean
  locked: boolean
  lights: Lights
  reload: () => Promise<unknown>
}) {
  const [busy, setBusy] = useState(false)
  const { mode, gesture, channel, lit } = held ?? { mode: 'none' as const, gesture: PRESS, channel: undefined, lit: null }
  const key = { instance, rows }
  const settings = <a href={`#/input-devices/${short}/settings`}>Settings</a>
  const save = (body: KeyIndicatorBody | null) =>
    body &&
    void mutateBusy('indicator', setBusy, async () => {
      await stored(api.setKeyIndicator(ADAPTER, short, instance, body), 'indicator')
      await reload()
    })
  const noLamps = (wanted: string) => (lampsOf(key, wanted).length > 0 ? null : 'This gesture has no lamps to follow')
  const noLight = (wanted: string) =>
    wanted !== 'light' || gestureWithLamps(key, gesture) !== null ? null : 'No gesture of this key has lamps to follow'
  return (
    <Card
      as="aside"
      title={`${title} · indicator`}
      action={
        mode !== 'none' && fitted && (
          <span class="ledstate">
            <span class={`led${lit ? ' lit' : ''}`} aria-hidden="true" />
            {shownText(lit)}
          </span>
        )
      }
    >
      <fieldset disabled={busy || locked || !fitted}>
        <FieldRow label="Shows" hint="One LED for the whole key.">
          <Chips
            label="Shows"
            choices={INDICATOR_MODES}
            on={mode}
            blocked={noLight}
            pick={(wanted) => save(bodyFor(wanted as KeyIndicator['mode'], key, gesture))}
          />
        </FieldRow>
        {mode !== 'none' && (
          <FieldRow label="Goes by" hint="The other gestures do not count.">
            <Chips
              label="Goes by"
              choices={INDICATOR_GESTURES}
              on={gesture}
              blocked={mode === 'light' ? noLamps : () => null}
              pick={(wanted) => save({ mode, gesture: wanted, channel })}
            />
          </FieldRow>
        )}
        {mode === 'light' && <LitWhileOn row={rowOf(rows, instance, gesture)} lights={lights} />}
        {mode === 'own' && <SharedThrough channel={channel} lights={lights} pick={(wanted) => save({ mode, gesture, channel: wanted })} />}
      </fieldset>
      {mode !== 'none' && fitted && <RulesToo short={short} instance={instance} />}
      {!fitted && <NotFitted settings={settings} />}
      {mode !== 'none' && fitted && (
        <div class="foot">
          <span>Brightness is on {settings}.</span>
        </div>
      )}
    </Card>
  )
}
