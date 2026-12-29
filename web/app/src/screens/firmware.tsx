import { useEffect, useState } from 'preact/hooks'

import { api } from '../api/client'
import type { FirmwareState } from '../api/types'
import { Card, FieldRow } from '../components/ui'
import { usePoll } from '../hooks'
import { bytes } from '../format'
import { errorMessage, notify } from '../toast'
import { ButtonFirmwareSection } from './button-firmware'
import { urlProblem } from './firmware-url'

const POLL_MS = 2000

const ACTIVE_POLL_MS = 1000

const URL_MAX = 96

const STATE_LABEL: Record<FirmwareState['update']['state'], string> = {
  idle: 'Idle',
  downloading: 'Downloading',
  finishing: 'Writing',
  ready_to_reboot: 'Written — rebooting',
  failed: 'Failed',
}

const WHY: Record<string, string> = {
  bad_url: 'The URL was refused before anything was fetched.',
  fetch_failed:
    'The download failed or the image was incomplete. Check the URL and file size before retrying.',
  no_ota_slot: 'No inactive slot is available for this update.',
  write_failed: 'The flash write failed. The running image is unchanged.',
  invalid_image:
    'The downloaded image is not a valid application — the controller refused to select it.',
  cancelled: 'The download timed out. Check the connection and retry.',
  no_memory:
    'The controller ran out of memory before writing the image. Try again when it is less busy.',
}

function isActive(state: FirmwareState['update']['state']): boolean {
  return state === 'downloading' || state === 'finishing' || state === 'ready_to_reboot'
}

function Progress({ update }: { update: FirmwareState['update'] }) {
  const pct = update.percent
  return (
    <div class="body">
      <div class="fw-progline">
        <span class="st">{STATE_LABEL[update.state]}</span>
        {pct != null && <span class="pct">{pct}%</span>}
        <span class="spacer" />
        <span class="bytes">
          {bytes(update.downloaded_bytes)}
          {update.total_bytes > 0 ? ` / ${bytes(update.total_bytes)}` : ''}
        </span>
      </div>
      {pct == null ? (
        <div class="fw-hint">The server did not report the image size. Progress is shown in bytes.</div>
      ) : (
        <div class="fw-prog" role="progressbar" aria-label="Firmware download" aria-valuenow={pct}>
          <i style={{ width: `${pct}%` }} />
        </div>
      )}
      <div class="fw-hint">
        Background polling is held off until this finishes, and the controller reboots on its
        own — it drops off the network for a few seconds.
      </div>
    </div>
  )
}

function Failure({ code }: { code: string }) {
  return (
    <div class="body">
      <div class="fw-fail">
        <div>
          <div class="code">{code}</div>
          <div class="why">{WHY[code] ?? 'The update did not complete.'}</div>
        </div>
      </div>
    </div>
  )
}

function UpdateForm({
  state,
  offline,
  onStarted,
}: {
  state: FirmwareState
  offline: boolean
  onStarted: () => Promise<void>
}) {
  const [edit, setEdit] = useState<string | null>(null)
  const draft = edit ?? state.update.url
  const [busy, setBusy] = useState(false)
  const problem = draft ? urlProblem(draft, URL_MAX) : null
  const locked = offline || busy || isActive(state.update.state)

  async function start() {
    if (locked || !draft || problem) return
    setBusy(true)
    try {
      await api.startFirmwareUpdate(draft)
      notify('Update started', 'info', 'The controller is fetching the image.')
      await onStarted()
    } catch (e) {
      notify('Update refused', 'failed', errorMessage(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div class="body">
      <div class="fw-urlrow">
        <input
          class={`fw-url${problem ? ' err' : ''}`}
          value={draft}
          aria-label="Firmware image URL"
          aria-describedby="firmware-hint"
          aria-invalid={problem != null}
          inputMode="url"
          spellcheck={false}
          placeholder="http://host/dali2rust.bin"
          disabled={locked}
          onInput={(e) => setEdit(e.currentTarget.value)}
        />
        <button
          class="btn primary"
          disabled={locked || !draft || problem != null}
          onClick={start}
        >
          {state.update.state === 'failed' ? 'Retry' : 'Update'}
        </button>
      </div>
      <div id="firmware-hint" aria-live="polite" class={`fw-hint${problem ? ' err' : ''}`}>
        {problem ??
          `http or https, up to ${URL_MAX} bytes. The controller downloads it, writes the other slot and reboots — about a minute.`}
      </div>
    </div>
  )
}

function ControllerFirmware() {
  const [pollMs, setPollMs] = useState<number>(POLL_MS)
  const { data, error, reload } = usePoll(() => api.firmware(), pollMs)
  const active = data ? isActive(data.update.state) : false
  useEffect(() => {
    setPollMs(active ? ACTIVE_POLL_MS : POLL_MS)
  }, [active])

  return (
    <section aria-labelledby="firmware-controller">
      <h2 id="firmware-controller">Controller</h2>
      {!data && !error && <div class="empty" role="status">Loading firmware state…</div>}
      {error && (
        <div class="fw-verify" role="status">
          <span class="t">
            <b>Could not refresh firmware status.</b> {data ? 'Showing the last known state. ' : ''}
            Retrying automatically.
          </span>
          <button class="btn" onClick={() => void reload()}>Retry now</button>
        </div>
      )}
      {data && <FirmwareDetails data={data} offline={!!error} reload={reload} />}
    </section>
  )
}

export function FirmwareScreen() {
  return (
    <div class="firmware">
      <div class="head">
        <h1>Firmware</h1>
        <span class="sub">System</span>
      </div>
      <ControllerFirmware />
      <ButtonFirmwareSection />
    </div>
  )
}

interface FirmwareDetailsProps {
  data: FirmwareState
  offline: boolean
  reload: () => Promise<void>
}

function FirmwareDetails({ data, offline, reload }: FirmwareDetailsProps) {
  return (
    <>
      {data.pending_verify && (
        <div class="fw-verify">
          <span class="t">
            <b>Verifying the new image.</b> A reset before verification finishes will restore
            the previous image.
          </span>
        </div>
      )}

      <Card title="Running image">
        <FieldRow label="Slot" hint="The partition running the current image.">
          <span class="fw-slot">{data.running_slot || '—'}</span>
        </FieldRow>
        {!data.ota_capable && (
          <FieldRow
            label="Network update"
            hint="This controller has no inactive slot available for a network update."
          >
            <span class="fw-unavail">unavailable</span>
          </FieldRow>
        )}
      </Card>

      {isActive(data.update.state) && (
        <Card title="Update in progress">
          <Progress update={data.update} />
        </Card>
      )}

      {data.update.state === 'failed' && data.update.error && (
        <Card title="Last update">
          <Failure code={data.update.error} />
        </Card>
      )}

      {data.ota_capable && (
        <Card title="Update from a URL">
          <UpdateForm state={data} offline={offline} onStarted={reload} />
        </Card>
      )}
    </>
  )
}
