import { useEffect, useRef } from 'preact/hooks'

import { api } from '../api/client'
import type { InputDeviceSummary } from '../api/types'
import { ADAPTER } from '../format'
import { RECONCILE_MS, useLive } from '../hooks'
import { NO_BUTTONS, readButtons } from './button-reads'
import { buttonAddresses } from './button-view'
import { OWN_DEVICE_TYPES } from './cluster-inputs-view'

export function useButtons(rows: Pick<InputDeviceSummary, 'short_address' | 'product'>[]) {
  const addresses = buttonAddresses(rows)
  const held = useRef(NO_BUTTONS)
  const round = useRef(0)
  const read = async () => {
    const mine = ++round.current
    const superseded = () => mine !== round.current
    const buttons = await readButtons(addresses, held.current, (short) => api.inputButton(ADAPTER, short), superseded)
    if (!superseded()) held.current = buttons
    return buttons
  }
  useEffect(() => () => void ++round.current, [])
  const { data, reload } = useLive(read, ['input'], {
    intervalMs: RECONCILE_MS,
    deps: [addresses.join(',')],
    onEvent: (event) => !OWN_DEVICE_TYPES.has(event.type),
  })
  return { buttons: data ?? NO_BUTTONS, reload }
}
