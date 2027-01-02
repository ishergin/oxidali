import type { ComponentChildren } from 'preact'

import type { ButtonStep, KeyStep, KeyTarget } from '../api/types'
import { Num } from '../components/number-text'
import { type Choice, optionCode, type OptionGroup } from '../components/options'
import { Select } from '../components/select'
import { LEVEL_MAX, lightShare, SCENE_COUNT } from '../format'
import { KELVIN, MAX_PAUSE_MS, MAX_STEPS, OWN_STEP_CHOICES, STEP_CHOICES, hexOf, rgbOf, withCommand } from './key-form'
import { changesSettings, isRaw, withFrame } from './key-frames'
import { type KeyNames, kelvinOf, mirekOf, placeName, targetName } from './key-view'

export type Place = NonNullable<ButtonStep['target']>

const SCENES = Array.from({ length: SCENE_COUNT }, (_, scene) => scene)

export function Field({ k, hint, children }: { k: string; hint?: string; children: ComponentChildren }) {
  return (
    <div class="attr kf">
      <span class="k">
        {k}
        {hint && <span class="rowhint">{hint}</span>}
      </span>
      <span class="v">{children}</span>
    </div>
  )
}

export function YesNo({ label, value, change }: { label: string; value: boolean; change: (value: boolean) => void }) {
  return (
    <span class="picks" role="group" aria-label={label}>
      <button class={`selchip${value ? ' on' : ''}`} aria-pressed={value} onClick={() => change(true)}>
        yes
      </button>
      <button class={`selchip${value ? '' : ' on'}`} aria-pressed={!value} onClick={() => change(false)}>
        no
      </button>
    </span>
  )
}

export function OnePlace<T>({
  label,
  value,
  text,
  groups,
  none,
  pick,
}: {
  label: string
  value: T | null | undefined
  text: (value: T) => string
  groups: readonly OptionGroup<T>[]
  none?: string
  pick: (value: T | null) => void
}) {
  const listed = groups.some((group) => group.options.some((option) => optionCode(option.value) === optionCode(value)))
  const choices: Choice<T | null>[] = none !== undefined || value == null ? [[null, none ?? 'pick a lamp']] : []
  if (value != null && !listed) choices.push([value, text(value)])
  return <Select<T | null> label={label} bad={value === undefined} value={value ?? null} choices={choices} groups={groups} pick={pick} />
}

export function Places<T>({
  label,
  values,
  text,
  groups,
  most,
  optional,
  change,
}: {
  label: string
  values: readonly T[]
  text: (value: T) => string
  groups: readonly OptionGroup<T>[]
  most: number
  optional?: boolean
  change: (values: T[]) => void
}) {
  const taken = values.map(optionCode)
  const left = groups.map((group) => ({ ...group, options: group.options.filter(({ value }) => !taken.includes(optionCode(value))) }))
  return (
    <>
      {values.map((value) => (
        <span class="tg" key={optionCode(value)}>
          {text(value)}
          <button aria-label={`Remove ${text(value)}`} onClick={() => change(values.filter((one) => one !== value))}>
            ×
          </button>
        </span>
      ))}
      {values.length < most && (
        <Select<T | null>
          label={`Add ${label}`}
          bad={!optional && values.length === 0}
          value={null}
          choices={[[null, '+ add']]}
          groups={left}
          pick={(picked) => picked !== null && change([...values, picked])}
        />
      )}
    </>
  )
}

export function Level({ label, value, change }: { label: string; value: number; change: (level: number) => void }) {
  return (
    <>
      <input
        class="lvl"
        type="range"
        min="1"
        max={LEVEL_MAX}
        value={value}
        aria-label={label}
        onChange={(e) => change(Number(e.currentTarget.value))}
      />
      <Num label={`${label}, level`} value={value} min={1} max={LEVEL_MAX} change={change} />
      <span class="unit">{lightShare(value)}</span>
    </>
  )
}

export function ScenePick({ value, names, pick }: { value: number; names: KeyNames; pick: (scene: number) => void }) {
  const text = (scene: number) => (names.scenes.get(scene) ? `${scene} · ${names.scenes.get(scene)}` : `scene ${scene}`)
  return <Select label="Scene" value={value} choices={SCENES.map((scene) => [scene, text(scene)])} pick={pick} />
}

export function ColourPick({ value, pick }: { value: readonly number[]; pick: (rgb: [number, number, number]) => void }) {
  return <input type="color" aria-label="Colour" value={hexOf(value)} onChange={(e) => pick(rgbOf(e.currentTarget.value))} />
}

export function KelvinOfMirek({ label, mirek, change }: { label: string; mirek: number; change: (mirek: number) => void }) {
  return <Num label={label} value={kelvinOf(mirek)} {...KELVIN} step={100} change={(kelvin) => change(mirekOf(kelvin))} />
}

type AnyStep = KeyStep & Omit<ButtonStep, 'target'>

function FrameField({ step, change }: { step: ButtonStep; change: (step: ButtonStep) => void }) {
  const put = (typed: string) => change(withFrame(step, typed))
  return <input class="num frame" aria-label="Frame, hex" placeholder={step.command === 'raw16' ? 'FE00' : 'FFFE00'} value={step.frame} onChange={(e) => put(e.currentTarget.value)} />
}

function TwiceField({ step, change }: { step: ButtonStep; change: (step: ButtonStep) => void }) {
  return (
    <label class="twice">
      <input type="checkbox" checked={step.twice} disabled={changesSettings(step)} onChange={(e) => change({ ...step, twice: e.currentTarget.checked })} />
      twice
    </label>
  )
}

function Operand({ step, names, change }: { step: AnyStep; names: KeyNames; change: (step: Partial<AnyStep>) => void }) {
  if (step.level !== undefined) return <Num label="Level" value={step.level} min={1} max={LEVEL_MAX} change={(level) => change({ level })} />
  if (step.scene !== undefined) return <ScenePick value={step.scene} names={names} pick={(scene) => change({ scene })} />
  if (step.rgb !== undefined) return <ColourPick value={step.rgb} pick={(rgb) => change({ rgb })} />
  if (step.pause_ms !== undefined)
    return <Num label="Pause, ms" value={step.pause_ms} min={1} max={MAX_PAUSE_MS} step={100} change={(pause_ms) => change({ pause_ms })} />
  if (step.kelvin !== undefined)
    return <Num label="Kelvin" value={step.kelvin} {...KELVIN} step={100} change={(kelvin) => change({ kelvin })} />
  if (step.mirek !== undefined) return <KelvinOfMirek label="Kelvin" mirek={step.mirek} change={(mirek) => change({ mirek })} />
  return <span />
}

function CommandPick({ step, choices, pick }: { step: AnyStep; choices: typeof STEP_CHOICES; pick: (command: string) => void }) {
  const known = choices.some(([, commands]) => commands.some(([command]) => command === step.command))
  const groups = choices.map(([label, commands]) => ({ label, options: commands.map(([value, text]) => ({ value, label: text })) }))
  const unlisted: Choice<string>[] = known ? [] : [[step.command, step.command.replaceAll('_', ' ')]]
  return <Select<string> label="Command" value={step.command} choices={unlisted} groups={groups} pick={pick} />
}

export function Steps<S extends KeyStep | ButtonStep>({
  steps,
  names,
  groups,
  own,
  change,
}: {
  steps: readonly S[]
  names: KeyNames
  groups: readonly OptionGroup<NonNullable<S['target']>>[]
  own?: boolean
  change: (steps: S[]) => void
}) {
  type Target = NonNullable<S['target']>
  const text = (target: Target) =>
    'adapter_id' in target || target.scope === 'cluster_channel' ? targetName(target as KeyTarget, names) : placeName(target as Place, names)
  const put = (at: number, step: S) => change(steps.map((held, index) => (index === at ? step : held)))
  const lastTarget = steps.findLast((step) => step.target !== undefined)?.target
  const commanded = (step: S, command: string): S => {
    const next = withCommand(step, command, lastTarget) as S & { kelvin?: number }
    if (!own || next.kelvin === undefined) return next
    const { kelvin, ...rest } = next
    return { ...rest, mirek: mirekOf(kelvin) } as unknown as S
  }
  return (
    <>
      {steps.map((step, index) => (
        <div class="step" key={index}>
          <span>{index + 1}</span>
          <CommandPick step={step as AnyStep} choices={own ? OWN_STEP_CHOICES : STEP_CHOICES} pick={(command) => put(index, commanded(step, command))} />
          {step.command === 'pause' && <span />}
          {isRaw(step.command) && <FrameField step={step as ButtonStep} change={(next) => put(index, next as S)} />}
          {step.command !== 'pause' && !isRaw(step.command) && (
            <OnePlace
              label="Lamp"
              value={step.target as Target | undefined}
              text={text}
              groups={groups}
              pick={(target) => put(index, { ...step, target: target ?? undefined })}
            />
          )}
          {isRaw(step.command) ? (
            <TwiceField step={step as ButtonStep} change={(next) => put(index, next as S)} />
          ) : (
            <Operand step={step as AnyStep} names={names} change={(part) => put(index, { ...step, ...part } as S)} />
          )}
          <button class="x" aria-label={`Remove command ${index + 1}`} onClick={() => change(steps.filter((_, at) => at !== index))}>
            ×
          </button>
          {changesSettings(step as ButtonStep) && <span class="note">Changes settings inside devices, so it goes twice.</span>}
        </div>
      ))}
      {steps.length < MAX_STEPS && (
        <div class="addstep">
          <button class="btn sm ghost" onClick={() => change([...steps, commanded({ command: 'level', target: lastTarget } as S, 'level')])}>
            + Add a command
          </button>
        </div>
      )}
    </>
  )
}
