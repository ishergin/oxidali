import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'
import type { ObservedValue, RuntimeState } from '../api/types'
import { ago, hex2, lampState, LEVEL_MAX, type OpOutcome, opStatusChip, opStatusLabel } from '../format'
import { useVerifying } from '../observation'
import { draftAfterPoll, draftAfterRefusal, type SliderDraft } from '../slider-draft'
import { type CctRange, cctSliderView } from './cct-view'
import { nextTap } from './confirm-tap'
import { blurCommits } from './text-commit'

const IME_PROCESS_KEY_CODE = 229

function isImeComposing(e: KeyboardEvent): boolean {
  return e.isComposing || e.keyCode === IME_PROCESS_KEY_CODE
}

const CONFIRM_MS = 3000

export function useConfirmTap<K extends string>(confirmMs = CONFIRM_MS): [K | null, (key: K, act: () => void) => void] {
  const [armed, setArmed] = useState<K | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  useEffect(
    () => () => {
      if (timer.current != null) clearTimeout(timer.current)
    },
    [],
  )
  const tap = (key: K, act: () => void) => {
    if (timer.current != null) clearTimeout(timer.current)
    timer.current = null
    const next = nextTap(armed, key)
    setArmed(next.armed)
    if (next.act) return act()
    timer.current = setTimeout(() => setArmed(null), confirmMs)
  }
  return [armed, tap]
}

export function OpStatus({ op }: { op: OpOutcome }) {
  return <Chip {...opStatusChip(op)}>{opStatusLabel(op)}</Chip>
}

export function Chip({
  cls,
  spin,
  title,
  children,
}: {
  cls: string
  spin?: boolean
  title?: string
  children: ComponentChildren
}) {
  return (
    <span class={`chip ${cls}${spin ? ' spin' : ''}`} title={title}>
      <span class="dot" />
      {children}
    </span>
  )
}

export function Badge({
  cls,
  children,
}: {
  cls?: string
  children: ComponentChildren
}) {
  return <span class={`badge${cls ? ` ${cls}` : ''}`}>{children}</span>
}

export function Card({
  title,
  action,
  span2,
  children,
}: {
  title: string
  action?: ComponentChildren
  span2?: boolean
  children: ComponentChildren
}) {
  return (
    <div class={`card${span2 ? ' span2' : ''}`}>
      <header>
        <h3>{title}</h3>
        {action}
      </header>
      {children}
    </div>
  )
}

export function EditableText({
  value,
  cls,
  placeholder,
  autoFocus,
  disabled,
  inputMode,
  label,
  onCommit,
  onCancel,
}: {
  value: string
  cls?: string
  placeholder?: string
  autoFocus?: boolean
  disabled?: boolean
  inputMode?: 'numeric' | 'decimal' | 'text'
  label?: string
  onCommit: (v: string) => void
  onCancel?: () => void
}) {
  const klass = cls ?? 'inp'
  const [draft, setDraft] = useState<string | null>(null)
  const cancelled = useRef(false)
  const atFocus = useRef<string | null>(null)
  const didAutoFocus = useRef(false)
  return (
    <input
      class={klass}
      value={draft ?? value}
      placeholder={placeholder}
      disabled={disabled}
      inputMode={inputMode}
      aria-label={label}
      ref={(el) => {
        if (autoFocus && el && !didAutoFocus.current) {
          didAutoFocus.current = true
          el.focus()
        }
      }}
      onFocus={(e) => {
        atFocus.current = e.currentTarget.value
        setDraft(e.currentTarget.value)
      }}
      onInput={(e) => setDraft(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (isImeComposing(e)) return
        if (e.key === 'Enter') e.currentTarget.blur()
        if (e.key === 'Escape') {
          cancelled.current = true
          e.currentTarget.blur()
        }
      }}
      onBlur={(e) => {
        const v = e.currentTarget.value
        const commits = blurCommits(v, atFocus.current, cancelled.current)
        setDraft(null)
        cancelled.current = false
        atFocus.current = null
        if (commits) onCommit(v)
        else onCancel?.()
      }}
    />
  )
}

export function EditableName({
  value,
  cls,
  placeholder,
  autoFocus,
  disabled,
  title,
  onCommit,
  onCancel,
  onDismiss,
}: {
  value: string
  cls?: string
  placeholder?: string
  autoFocus?: boolean
  disabled?: boolean
  title?: string
  onCommit: (v: string) => void
  onCancel?: () => void
  onDismiss?: () => void
}) {
  const [draft, setDraft] = useState<string | null>(null)
  const didAutoFocus = useRef(false)
  const dirty = draft !== null && draft !== value
  const klass = cls ?? 'name-edit'

  const commit = () => {
    const next = draft === null ? null : draft.trim()
    setDraft(null)
    if (next !== null && next !== '' && next !== value) onCommit(next)
    else onCancel?.()
  }
  const cancel = () => {
    setDraft(null)
    onCancel?.()
  }

  return (
    <span class="name-edit-wrap">
      <input
        class={`${klass}${dirty ? ' dirty' : ''}`}
        value={draft ?? value}
        placeholder={placeholder}
        disabled={disabled}
        title={title}
        ref={(el) => {
          if (autoFocus && el && !didAutoFocus.current) {
            didAutoFocus.current = true
            el.focus()
          }
        }}
        onFocus={(e) => setDraft(e.currentTarget.value)}
        onInput={(e) => setDraft(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (isImeComposing(e)) return
          if (e.key === 'Enter') commit()
          if (e.key === 'Escape') cancel()
        }}
        onBlur={() => {
          if (!dirty) {
            setDraft(null)
            onDismiss?.()
          }
        }}
      />
      {dirty && (
        <span class="name-acts">
          <button
            class="namebtn ok"
            title="Apply"
            onMouseDown={(e) => e.preventDefault()}
            onClick={commit}
          >
            ✓
          </button>
          <button
            class="namebtn no"
            title="Cancel"
            onMouseDown={(e) => e.preventDefault()}
            onClick={cancel}
          >
            ✕
          </button>
        </span>
      )}
    </span>
  )
}

export function LampState({ state }: { state: RuntimeState }) {
  const s = lampState(state, useVerifying())
  const style = s.colour
    ? `--lamp:${s.colour}${s.glow ? `;--lamp-glow:${s.glow}` : ''}`
    : undefined
  return (
    <span class={`lampstate ${s.cls}`} title={s.title}>
      <span class="lampdot" style={style} />
      <span class="lamplv">{s.label}</span>
      {s.qualifier && <span class="lampcq">{s.qualifier}</span>}
    </span>
  )
}

export function Src({ ov }: { ov: ObservedValue<unknown> | undefined }) {
  if (!ov) {
    return (
      <span class="src stale">
        <span class="dot" />
        never read
      </span>
    )
  }
  if (ov.source === 'write_confirmed') {
    return (
      <span class="src written">
        <span class="dot" />
        written · {ago(ov.last_write_confirmed_ms ?? ov.last_read_ms)}
      </span>
    )
  }
  return (
    <span class="src readback">
      <span class="dot" />
      readback · {ago(ov.last_read_ms)}
    </span>
  )
}

export function ObservedRow({
  k,
  v,
  ov,
  wide = false,
  rowv = false,
}: {
  k: ComponentChildren
  v: ComponentChildren
  ov?: ObservedValue<unknown>
  wide?: boolean
  rowv?: boolean
}) {
  return (
    <div class={wide ? 'attr wide' : 'attr'}>
      <span class="k">{k}</span>
      <span class={`v${wide ? '' : ' plain'}${rowv ? ' rowv' : ''}`}>
        {v}
        {!wide && <span class="unit" />}
      </span>
      <Src ov={ov} />
    </div>
  )
}

export function AttrRow({
  k,
  v,
  plain = true,
  controls = false,
}: {
  k: ComponentChildren
  v: ComponentChildren
  plain?: boolean
  controls?: boolean
}) {
  return (
    <div class={controls ? 'attr controls' : 'attr'}>
      <span class="k">{k}</span>
      <span class={plain ? 'v plain' : 'v'}>
        {v}
        <span class="unit" />
      </span>
      <span />
    </div>
  )
}

function useSliderDraft(
  observed: number | null | undefined,
  onCommit: (value: number) => Promise<boolean>,
): { draft: SliderDraft; hold: (value: number) => void; commit: (value: number) => void } {
  const [draft, setDraft] = useState<SliderDraft>(null)
  useEffect(() => {
    const next = draftAfterPoll(draft, observed)
    if (next !== draft) setDraft(next)
  }, [observed, draft])
  const commit = (value: number) => {
    void onCommit(value).then((accepted) => {
      if (!accepted) setDraft((current) => draftAfterRefusal(current, value))
    })
  }
  return { draft, hold: setDraft, commit }
}

export function LevelSlider({
  value,
  max = LEVEL_MAX,
  mini,
  disabled,
  readout,
  text = String,
  label,
  onCommit,
}: {
  value: number
  max?: number
  mini?: boolean
  disabled?: boolean
  readout?: boolean
  text?: (level: number) => string
  label?: string
  onCommit: (level: number) => Promise<boolean>
}) {
  const { draft: local, hold, commit } = useSliderDraft(value, onCommit)
  const v = local ?? value
  const track = (
    <input
      type="range"
      class={`slider${mini ? ' mini' : ''}`}
      min={0}
      max={max}
      value={v}
      disabled={disabled}
      aria-label={label}
      style={`--pct:${(v / max) * 100}%`}
      onInput={(e) => hold(Number(e.currentTarget.value))}
      onChange={(e) => commit(Number(e.currentTarget.value))}
    />
  )
  if (!readout) return track
  return (
    <span class="lvlcell">
      {track}
      <span class={`lvlnum${local !== null ? ' draft' : ''}`}>{text(v)}</span>
    </span>
  )
}

export function BlindLevel({
  label,
  off = false,
  mini = true,
  onLevel,
}: {
  label: string
  off?: boolean
  mini?: boolean
  onLevel: (level: number) => void
}) {
  const sendLevel = (el: HTMLInputElement) => {
    const level = Number(el.value)
    el.value = '0'
    onLevel(level)
  }
  return (
    <input
      class={`slider${mini ? ' mini' : ''} blind`}
      type="range"
      min="0"
      max={LEVEL_MAX}
      defaultValue="0"
      disabled={off}
      aria-label={`Level of ${label}`}
      title="Drag and release to send; with the keyboard, move and press Enter"
      onPointerDown={(e) => {
        e.currentTarget.dataset.drag = '1'
      }}
      onChange={(e) => {
        const el = e.currentTarget
        if (el.dataset.drag !== '1') return
        delete el.dataset.drag
        sendLevel(el)
      }}
      onKeyDown={(e) => {
        if (e.key === 'Enter') sendLevel(e.currentTarget)
      }}
      onBlur={(e) => {
        e.currentTarget.value = '0'
        delete e.currentTarget.dataset.drag
      }}
    />
  )
}

export function LampLevel({
  lamp,
  level,
  onCommit,
}: {
  lamp: string
  level: number | null
  onCommit: (level: number) => Promise<boolean>
}) {
  if (level !== null) return <LevelSlider readout mini label={`Level of ${lamp}`} value={level} onCommit={onCommit} />
  return (
    <span class="lvlcell">
      <BlindLevel label={lamp} onLevel={(next) => void onCommit(next)} />
      <span class="lvlnum">—</span>
    </span>
  )
}

export function CctSlider({
  kelvin,
  onCommit,
  range,
  disabled,
}: {
  kelvin: number | null | undefined
  onCommit: (kelvin: number) => Promise<boolean>
  range?: CctRange | null
  disabled?: boolean
}) {
  const { draft: local, hold, commit } = useSliderDraft(kelvin, onCommit)
  const { min, max, value: v, clamped } = cctSliderView(kelvin, local, range)
  return (
    <>
      <span class="kelvin">{v} K</span>
      <input
        type="range"
        class="slider cct"
        min={min}
        max={max}
        step={50}
        value={v}
        disabled={disabled}
        onInput={(e) => hold(Number(e.currentTarget.value))}
        onChange={(e) => commit(Number(e.currentTarget.value))}
      />
      <span class="cct-range" title={range ? 'reported by the fixture' : 'fixture has not reported its range yet'}>
        {min}–{max} K{range ? '' : ' (default)'}
      </span>
      {clamped !== null && (
        <span class="cct-clamped" title="the gear ran at its own limit instead">
          asked {clamped} K &middot; gear {clamped > max ? `max ${max}` : `min ${min}`} K
        </span>
      )}
    </>
  )
}

export type RgbwafChannel = 'r' | 'g' | 'b' | 'w' | 'a' | 'f'

export function RgbInputs({
  values,
  dirty,
  compact,
  channels = ['r', 'g', 'b'],
  disabled,
  onInput,
}: {
  values: Partial<Record<RgbwafChannel, string | number>>
  dirty?: boolean
  compact?: boolean
  disabled?: boolean
  channels?: readonly RgbwafChannel[]
  onInput: (channel: RgbwafChannel, raw: string) => void
}) {
  const num = (v: string | number | undefined) =>
    typeof v === 'number' ? v : Number(v ?? 0) || 0
  return (
    <>
      <span
        class="swatch"
        style={`background:rgb(${num(values.r)},${num(values.g)},${num(values.b)})`}
      />
      {channels.map((c) => (
        <input
          key={c}
          class={`rgb-in${compact ? ' sm' : ''}${dirty ? ' dirty' : ''}`}
          value={values[c] ?? 0}
          title={c.toUpperCase()}
          disabled={disabled}
          onInput={(e) => onInput(c, e.currentTarget.value)}
        />
      ))}
    </>
  )
}

export function SelChip({
  on,
  onClick,
  disabled,
  children,
}: {
  on: boolean
  onClick: () => void
  disabled?: boolean
  children: string
}) {
  return (
    <button type="button" class={on ? 'selchip on' : 'selchip'} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  )
}

export function FieldRow({
  label,
  hint,
  stacked,
  children,
}: {
  label: string
  hint?: preact.ComponentChildren
  stacked?: boolean
  children: preact.ComponentChildren
}) {
  return (
    <div class={stacked ? 'fieldrow stacked' : 'fieldrow'}>
      <div class="fl">
        <label>{label}</label>
        {hint ? <p class="hint">{hint}</p> : null}
      </div>
      <div class="fc">{children}</div>
    </div>
  )
}

export function Switch({ on, onToggle, disabled }: { on: boolean; onToggle: () => void; disabled?: boolean }) {
  return (
    <span
      class={`switch${on ? ' on' : ''}`}
      role="switch"
      aria-checked={on}
      aria-disabled={disabled}
      onClick={disabled ? undefined : onToggle}
    >
      <span class="knob" />
    </span>
  )
}

export function TriSwitch({
  on,
  set,
  disabled,
}: {
  on: boolean | null
  set: (enabled: boolean) => void
  disabled?: boolean
}) {
  if (on !== null) return <Switch on={on} onToggle={() => set(!on)} disabled={disabled} />
  return (
    <span
      class="switch unknown"
      role="group"
      aria-label="State never read: disable or enable"
      title="Nothing proved this state: the left half disables, the right half enables"
    >
      <button class="half lo" aria-label="Disable" disabled={disabled} onClick={() => set(false)} />
      <button class="half hi" aria-label="Enable" disabled={disabled} onClick={() => set(true)} />
      <span class="knob" />
    </span>
  )
}

export function BitChips({
  value,
  bits,
}: {
  value: number
  bits: readonly (readonly [number, string] | readonly [number, string, string])[]
}) {
  return (
    <>
      {bits.map(([bit, label, tone]) => (
        <Chip key={label} cls={(value & bit) !== 0 ? tone ?? 'ok' : 'idle'}>
          {label}
        </Chip>
      ))}
      <span class="mono faint">{hex2(value)}</span>
    </>
  )
}

export function MatrixCell({
  desired,
  applied,
  disabled,
  locked,
  onToggle,
}: {
  desired: boolean
  applied: boolean
  disabled?: boolean
  locked?: boolean
  onToggle?: () => void
}) {
  if (disabled && !locked) return <span class="cell dis" />
  let cls = ''
  let mark: ComponentChildren = null
  if (desired && applied) {
    cls = 'on'
    mark = '✓'
  } else if (desired && !applied) {
    cls = 'add'
    mark = '✓'
  } else if (!desired && applied) {
    cls = 'rm'
    mark = <span class="x">✓</span>
  }
  if (locked) return <span class={`cell lock ${cls}`}>{mark}</span>
  return (
    <span class={`cell ${cls}`} onClick={onToggle}>
      {mark}
    </span>
  )
}
