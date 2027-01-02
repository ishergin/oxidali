import { useEffect, useState } from 'preact/hooks'
import { SaveActions } from '../components/save-bar'
import { doorsOf } from '../components/save-view'
import { useSettingsDraft } from '../hooks'
import { fieldsOnScreen } from './field-edits'
import { SETTINGS_DRAFT, useLeaveGuard } from './leave-guard'
import { applyDraft, editDraft, pendingFields, type FieldDraft, type SettingsSelection } from './settings-draft'

interface SettingsActionsProps {
  busy: boolean
  dirty: number
  discard: () => void
  apply: () => void
  blocked?: boolean
  fields?: string
}

export function useFieldSettings<T extends object>(
  title: string,
  read: () => Promise<T>,
  send: (patch: Partial<T>) => Promise<T>,
  selection?: SettingsSelection<T>,
  onApplied?: () => void,
) {
  const { data, error, busy, save } = useSettingsDraft(read)
  const [draft, setDraft] = useState<FieldDraft<T> | null>(null)
  useEffect(() => {
    if (data) setDraft((now) => now && editDraft(now, data, {}, selection))
  }, [data, selection])

  const edit = (change: Partial<T>) => {
    if (data && !busy) setDraft((now) => editDraft(now, data, change, selection))
  }
  const discard = () => setDraft(null)
  const patch = data && draft ? pendingFields(draft, data, selection) : {}
  const dirty = Object.keys(patch).length
  const shown = data && fieldsOnScreen(patch, data)
  const [, leaveBar] = useLeaveGuard(dirty > 0 ? SETTINGS_DRAFT : null, discard)
  const apply = () => {
    if (!draft || !dirty || busy) return
    void save(title, async () => {
      const saved = await applyDraft(draft, read, send, selection)
      discard()
      onApplied?.()
      return saved
    })
  }
  return { shown, error, edit, leaveBar, actions: { busy, dirty, discard, apply } }
}

export function SettingsActions({ busy, dirty, discard, apply, blocked = false, fields }: SettingsActionsProps) {
  return (
    <span class="footacts">
      <SaveActions busy={busy} {...doorsOf(dirty > 0, blocked)} count={dirty} why={dirty > 0 ? fields : undefined} discard={discard} save={apply} />
    </span>
  )
}
