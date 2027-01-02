import type { ComponentChildren, RefObject } from 'preact'
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks'
import type { ObservedValue, RuntimeState } from '../api/types'
import { ago, hex2, lampState, LEVEL_MAX, type OpOutcome, opStatusChip, opStatusLabel } from '../format'
import { useVerifying } from '../observation'
import { draftAfterPoll, draftAfterRefusal, type SliderDraft } from '../slider-draft'
import type { Keypad } from '../typed'
import { type BlindEvent, blindStep, UNTOUCHED } from './blind-level'
import { type CctRange, cctSliderView } from './cct-view'
import { nextTap } from './confirm-tap'
import { blurCommits } from './text-commit'

const IME_PROCESS_KEY_CODE = 229

function isImeComposing(e: KeyboardEvent): boolean {
  return e.isComposing || e.keyCode === IME_PROCESS_KEY_CODE
}

const CONFIRM_MS = 3000
export const CONFIRM_WITH_TEXT_MS = 10_000

export function useConfirmTap<K extends string>(confirmMs = CONFIRM_MS): [K | null, (key: K, act: () => void) => void] {
  const [armed, setArmed] = useState<K | null>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const tappedAt = useRef(Number.NEGATIVE_INFINITY)
  useEffect(
    () => () => {
      if (timer.current != null) clearTimeout(timer.current)
    },
    [],
  )
  const tap = (key: K, act: () => void) => {
    if (timer.current != null) clearTimeout(timer.current)
    timer.current = null
    const now = performance.now()
    const next = nextTap(armed, key, now - tappedAt.current)
    tappedAt.current = now
    setArmed(next.armed)
    if (next.act) return act()
    timer.current = setTimeout(() => setArmed(null), confirmMs)
  }
  return [armed, tap]
}

export function OpStatus({ op }: { op: OpOutcome }) {
  return <Chip {...opStatusChip(op)}>{opStatusLabel(op)}</Chip>
}

export type ChipTone = 'ok' | 'warn' | 'err' | 'info' | 'run' | 'idle' | 'muted' | 'refused'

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
  title,
  children,
}: {
  cls?: string
  title?: string
  children: ComponentChildren
}) {
  return (
    <span class={`badge${cls ? ` ${cls}` : ''}`} title={title}>
      {children}
    </span>
  )
}

interface CardProps {
  title: ComponentChildren
  action?: ComponentChildren
  as?: 'div' | 'section' | 'aside'
  level?: 2 | 3
  cls?: string
  span2?: boolean
  box?: RefObject<HTMLElement>
  heading?: RefObject<HTMLHeadingElement>
  children: ComponentChildren
}

export function Card({ title, action, as = 'div', level = 2, cls, span2, box, heading, children }: CardProps) {
  const Box = as as 'div'
  const Heading = `h${level}` as 'h2'
  return (
    <Box class={`card${span2 ? ' span2' : ''}${cls ? ` ${cls}` : ''}`} ref={box as RefObject<HTMLDivElement>}>
      <header>
        <Heading ref={heading} tabIndex={heading && -1}>
          {title}
        </Heading>
        {action}
      </header>
      {children}
    </Box>
  )
}

export function EditableText({
  value,
  cls,
  placeholder,
  autoFocus,
  disabled,
  bad,
  inputMode,
  label,
  onCommit,
  onCancel,
}: {
  value: string
  cls?: string
  bad?: boolean
  placeholder?: string
  autoFocus?: boolean
  disabled?: boolean
  inputMode?: Keypad
  label?: string
  onCommit: (v: string) => void
  onCancel?: () => void
}) {
  const klass = cls ?? 'txt'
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
      aria-invalid={bad}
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
  onTyped,
}: {
  value: string
  cls?: string
  placeholder?: string
  autoFocus?: boolean
  disabled?: boolean
  title?: string
  onCommit: (v: string) => void
  onCancel?: () => void
  onTyped?: (isTyped: boolean) => void
}) {
  const [draft, setDraft] = useState<string | null>(null)
  const didAutoFocus = useRef(false)
  const dirty = draft !== null && draft !== value
  const klass = cls ?? 'name-edit'
  useLayoutEffect(() => onTyped?.(dirty), [dirty])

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
          if (!dirty) setDraft(null)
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
        {!controls && <span class="unit" />}
      </span>
      {!controls && <span />}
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
  const touch = useRef(UNTOUCHED)
  const on = (event: BlindEvent) => (e: { currentTarget: HTMLInputElement }) => {
    const step = blindStep(touch.current, event)
    const level = Number(e.currentTarget.value)
    touch.current = step.touch
    if (step.sends || event === 'leave') e.currentTarget.value = '0'
    if (step.sends) onLevel(level)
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
      onPointerDown={on('press')}
      onInput={on('move')}
      onChange={on('release')}
      onKeyDown={(e) => e.key === 'Enter' && on('enter')(e)}
      onBlur={on('leave')}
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

export function FieldRow({
  label,
  hint,
  title,
  stacked,
  children,
}: {
  label: string
  hint?: ComponentChildren
  title?: string
  stacked?: boolean
  children: ComponentChildren
}) {
  return (
    <div class={stacked ? 'attr below bare' : 'attr controls'}>
      <div class="k" title={title}>
        {label}
        {hint && <div class="rowhint">{hint}</div>}
      </div>
      <div class="v">{children}</div>
    </div>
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
