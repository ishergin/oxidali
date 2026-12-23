import type { ComponentChildren } from 'preact'

import type { ButtonStep, KeyStep, KeyTarget } from '../api/types'
import { LEVEL_MAX, SCENE_COUNT } from '../format'
import { KELVIN, MAX_PAUSE_MS, MAX_STEPS, STEP_CHOICES, hexOf, rgbOf, withCommand } from './key-form'
import { type KeyNames, levelText, placeName, targetName } from './key-view'

export type Place = NonNullable<ButtonStep['target']>
export type Option<T> = { value: T; label: string }
export type OptionGroup<T> = { label: string; options: Option<T>[] }

const MIREK_PER_KELVIN = 1_000_000
const SCENES = Array.from({ length: SCENE_COUNT }, (_, scene) => scene)
const code = (value: unknown) => JSON.stringify(value)

export function Field({ k, hint, children }: { k: string; hint?: string; children: ComponentChildren }) {
  return (
    <div class="attr spread kf">
      <span class="k">
        {k}
        {hint && <span class="rowhint">{hint}</span>}
      </span>
      <span class="v">{children}</span>
    </div>
  )
}

export function Select<T extends string>({
  label,
  value,
  choices,
  disabled,
  pick,
}: {
  label: string
  value: T
  choices: readonly (readonly [T, string])[]
  disabled?: boolean
  pick: (choice: T) => void
}) {
  return (
    <select class="sel" aria-label={label} value={value} disabled={disabled} onChange={(e) => pick(e.currentTarget.value as T)}>
      {choices.map(([choice, text]) => (
        <option key={choice} value={choice}>
          {text}
        </option>
      ))}
    </select>
  )
}

export function Num({
  label,
  value,
  min,
  max,
  step,
  change,
}: {
  label: string
  value: number
  min: number
  max: number
  step?: number
  change: (value: number) => void
}) {
  const read = (raw: string) => {
    const typed = Math.round(Number(raw))
    if (raw !== '' && typed >= min && typed <= max) change(typed)
  }
  return (
    <input
      class="num"
      type="number"
      aria-label={label}
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => {
        read(e.currentTarget.value)
        e.currentTarget.value = String(value)
      }}
    />
  )
}

function OptionGroups<T>({ groups }: { groups: readonly OptionGroup<T>[] }) {
  return (
    <>
      {groups
        .filter((group) => group.options.length > 0)
        .map((group) => (
          <optgroup key={group.label} label={group.label}>
            {group.options.map(({ value, label }) => (
              <option key={code(value)} value={code(value)}>
                {label}
              </option>
            ))}
          </optgroup>
        ))}
    </>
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
  const listed = groups.some((group) => group.options.some((option) => code(option.value) === code(value)))
  return (
    <select
      class="sel"
      aria-label={label}
      aria-invalid={value === undefined}
      value={value == null ? '' : code(value)}
      onChange={(e) => pick(e.currentTarget.value === '' ? null : (JSON.parse(e.currentTarget.value) as T))}
    >
      {(none !== undefined || value == null) && <option value="">{none ?? 'pick a lamp'}</option>}
      {value != null && !listed && <option value={code(value)}>{text(value)}</option>}
      <OptionGroups groups={groups} />
    </select>
  )
}

export function Places<T>({
  label,
  values,
  text,
  groups,
  most,
  change,
}: {
  label: string
  values: readonly T[]
  text: (value: T) => string
  groups: readonly OptionGroup<T>[]
  most: number
  change: (values: T[]) => void
}) {
  const taken = values.map(code)
  const left = groups.map((group) => ({ ...group, options: group.options.filter(({ value }) => !taken.includes(code(value))) }))
  return (
    <>
      {values.map((value) => (
        <span class="tg" key={code(value)}>
          {text(value)}
          <button aria-label={`Remove ${text(value)}`} onClick={() => change(values.filter((one) => one !== value))}>
            ×
          </button>
        </span>
      ))}
      {values.length < most && (
        <select
          class="sel"
          aria-label={`Add ${label}`}
          aria-invalid={values.length === 0}
          value=""
          onChange={(e) => {
            const picked = e.currentTarget.value
            e.currentTarget.value = ''
            if (picked !== '') change([...values, JSON.parse(picked) as T])
          }}
        >
          <option value="">+ add</option>
          <OptionGroups groups={left} />
        </select>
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
      <span class="unit">{levelText(value)}</span>
    </>
  )
}

export function ScenePick({ value, names, pick }: { value: number; names: KeyNames; pick: (scene: number) => void }) {
  const text = (scene: number) => (names.scenes.get(scene) ? `${scene} · ${names.scenes.get(scene)}` : `scene ${scene}`)
  const choices = SCENES.map((scene) => [String(scene), text(scene)] as const)
  return <Select label="Scene" value={String(value)} choices={choices} pick={(scene) => pick(Number(scene))} />
}

export function ColourPick({ value, pick }: { value: readonly number[]; pick: (rgb: [number, number, number]) => void }) {
  return <input type="color" aria-label="Colour" value={hexOf(value)} onChange={(e) => pick(rgbOf(e.currentTarget.value))} />
}

type AnyStep = KeyStep & Omit<ButtonStep, 'target'>

function Operand({ step, names, change }: { step: AnyStep; names: KeyNames; change: (step: Partial<AnyStep>) => void }) {
  if (step.level !== undefined) return <Num label="Level" value={step.level} min={1} max={LEVEL_MAX} change={(level) => change({ level })} />
  if (step.scene !== undefined) return <ScenePick value={step.scene} names={names} pick={(scene) => change({ scene })} />
  if (step.rgb !== undefined) return <ColourPick value={step.rgb} pick={(rgb) => change({ rgb })} />
  if (step.pause_ms !== undefined)
    return <Num label="Pause, ms" value={step.pause_ms} min={1} max={MAX_PAUSE_MS} step={100} change={(pause_ms) => change({ pause_ms })} />
  if (step.kelvin !== undefined)
    return <Num label="Kelvin" value={step.kelvin} {...KELVIN} step={100} change={(kelvin) => change({ kelvin })} />
  if (step.mirek !== undefined) {
    const kelvin = Math.round(MIREK_PER_KELVIN / step.mirek)
    return <Num label="Kelvin" value={kelvin} {...KELVIN} step={100} change={(next) => change({ mirek: Math.round(MIREK_PER_KELVIN / next) })} />
  }
  return <span class="mono">{step.frame ?? ''}</span>
}

function CommandPick({ step, pick }: { step: AnyStep; pick: (command: string) => void }) {
  const known = STEP_CHOICES.some(([, commands]) => commands.some(([command]) => command === step.command))
  return (
    <select class="sel" aria-label="Command" value={step.command} onChange={(e) => pick(e.currentTarget.value)}>
      {!known && <option value={step.command}>{step.command.replaceAll('_', ' ')}</option>}
      {STEP_CHOICES.map(([label, commands]) => (
        <optgroup key={label} label={label}>
          {commands.map(([command, text]) => (
            <option key={command} value={command}>
              {text}
            </option>
          ))}
        </optgroup>
      ))}
    </select>
  )
}

export function Steps<S extends KeyStep | ButtonStep>({
  steps,
  names,
  groups,
  asMirek,
  change,
}: {
  steps: readonly S[]
  names: KeyNames
  groups: readonly OptionGroup<NonNullable<S['target']>>[]
  asMirek?: boolean
  change: (steps: S[]) => void
}) {
  type Target = NonNullable<S['target']>
  const text = (target: Target) =>
    'adapter_id' in target || target.scope === 'cluster_channel' ? targetName(target as KeyTarget, names) : placeName(target as Place, names)
  const put = (at: number, step: S) => change(steps.map((held, index) => (index === at ? step : held)))
  const lastTarget = steps.findLast((step) => step.target !== undefined)?.target
  const commanded = (step: S, command: string): S => {
    const next = withCommand(step, command, lastTarget) as S & { kelvin?: number }
    if (!asMirek || next.kelvin === undefined) return next
    const { kelvin, ...rest } = next
    return { ...rest, mirek: Math.round(MIREK_PER_KELVIN / kelvin) } as unknown as S
  }
  return (
    <>
      {steps.map((step, index) => (
        <div class="step" key={index}>
          <span>{index + 1}</span>
          <CommandPick step={step as AnyStep} pick={(command) => put(index, commanded(step, command))} />
          {step.command === 'pause' || step.command.startsWith('raw') ? (
            <span />
          ) : (
            <OnePlace
              label="Lamp"
              value={step.target as Target | undefined}
              text={text}
              groups={groups}
              pick={(target) => put(index, { ...step, target: target ?? undefined })}
            />
          )}
          <Operand step={step as AnyStep} names={names} change={(part) => put(index, { ...step, ...part } as S)} />
          <button class="x" aria-label={`Remove command ${index + 1}`} onClick={() => change(steps.filter((_, at) => at !== index))}>
            ×
          </button>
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
