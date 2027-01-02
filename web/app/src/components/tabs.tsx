import type { ComponentChildren } from 'preact'

export interface Tab<T> {
  value: T
  text: ComponentChildren
  hint?: string | number
  href?: string
}

interface TabsProps<T> {
  label: string
  tabs: readonly Tab<T>[]
  on: T | null
  pick?: (value: T) => void
}

function TabItem({ tab: { text, hint, href }, active, pick }: { tab: Tab<unknown>; active: boolean; pick?: () => void }) {
  const looks = { class: active ? 'ptab active' : 'ptab', 'aria-current': active ? ('page' as const) : undefined }
  const inside = (
    <>
      {text}
      {hint !== undefined && <span class="hint">{hint}</span>}
    </>
  )
  if (href !== undefined)
    return (
      <a {...looks} href={href}>
        {inside}
      </a>
    )
  return (
    <button type="button" {...looks} onClick={pick}>
      {inside}
    </button>
  )
}

export function Tabs<T extends string | number>({ label, tabs, on, pick }: TabsProps<T>) {
  return (
    <>
      <nav class="ptabs" aria-label={label}>
        {tabs.map((tab) => (
          <TabItem key={tab.value} tab={tab} active={tab.value === on} pick={pick && (() => pick(tab.value))} />
        ))}
      </nav>
      <div class="ptabline" />
    </>
  )
}
