import { useState } from 'preact/hooks'

import type { ButtonDeed } from '../api/types'
import { Field } from './key-fields'
import { sentRows, timeTaken } from './key-sent'

const counted = (frames: number) => `${frames} ${frames === 1 ? 'frame' : 'frames'}`

export function SentFrames({ deed, group }: { deed: ButtonDeed; group: number | null }) {
  const [shown, show] = useState(false)
  return (
    <>
      <Field k="DALI frames" hint={shown && group !== null ? 'The first frame asks whether a controller is active. These commands follow if no controller answers.' : undefined}>
        <button class="btn sm ghost" aria-expanded={shown} onClick={() => show(!shown)}>
          {shown ? 'Hide' : 'Show'}
        </button>
      </Field>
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
