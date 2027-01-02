import { useState } from 'preact/hooks'

import type { ButtonDeed } from '../api/types'
import { FieldRow } from '../components/ui'
import { sentRows, timeTaken } from './key-sent'

const counted = (frames: number) => `${frames} ${frames === 1 ? 'frame' : 'frames'}`

export function SentFrames({ deed, group }: { deed: ButtonDeed; group: number | null }) {
  const [shown, show] = useState(false)
  return (
    <>
      <FieldRow label="DALI frames" hint={shown && group !== null ? 'The first two ask whether a controller is there. Nobody answers.' : undefined}>
        <button class="btn sm ghost" aria-expanded={shown} onClick={() => show(!shown)}>
          {shown ? 'Hide' : 'Show'}
        </button>
      </FieldRow>
      {shown &&
        sentRows(deed, group).map(({ when, sent: { frames, ms } }) => (
          <div class="sent" key={when}>
            <span>
              {when && `${when}: `}
              {counted(frames.length)}, {timeTaken(ms)}
            </span>
            <code>
              {frames.map((frame, index) => (
                <span key={index}>{frame}</span>
              ))}
            </code>
          </div>
        ))}
    </>
  )
}
