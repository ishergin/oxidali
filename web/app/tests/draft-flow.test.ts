import assert from 'node:assert/strict'
import test from 'node:test'

import { type DraftKind, type DraftState, edited, ended, entryDraft, fieldDraft, sendDraft, sending, TEXT_DRAFT } from '../src/screens/draft-flow.js'

interface Typed<D> {
  kind: DraftKind<D>
  first: D
  typedMeanwhile: (now: D) => D
  isWritten?: boolean
}

const keepAll = <D>(edits: D) => edits

async function saving<D>({ kind, first, typedMeanwhile, isWritten = true }: Typed<D>) {
  let state: DraftState<D> = sending({ edits: first, sent: null })
  const steps: string[] = []
  const result = await sendDraft({
    send: async () => {
      steps.push('send')
      state = edited(state, typedMeanwhile(state.edits), keepAll)
      return isWritten
    },
    reload: async () => void steps.push('reload'),
    end: (wasWritten) => {
      steps.push('end')
      state = ended(state, kind, wasWritten)
    },
  })
  return { edits: state.edits, steps, result, isBusy: state.sent !== null }
}

test('what was sent leaves the draft only after the fresh read is on the screen', async () => {
  const kind = fieldDraft<{ enabled: boolean }>()
  const { edits, steps, result } = await saving({ kind, first: { enabled: false }, typedMeanwhile: (now) => now })
  assert.deepEqual(steps, ['send', 'reload', 'end'])
  assert.deepEqual(edits, {})
  assert.equal(kind.isEmpty(edits), true)
  assert.equal(result, true)
})

test('a write that did not land keeps the draft and reads nothing', async () => {
  const kind = fieldDraft<{ enabled: boolean }>()
  const { edits, steps, result } = await saving({ kind, first: { enabled: false }, typedMeanwhile: (now) => now, isWritten: false })
  assert.deepEqual(steps, ['send', 'end'])
  assert.deepEqual(edits, { enabled: false })
  assert.equal(result, false)
})

test('cells of a matrix changed during the apply stay in the draft', async () => {
  const kind = entryDraft<string, boolean>()
  const { edits } = await saving({
    kind,
    first: new Map([['1:0', true], ['2:0', true], ['3:0', false]]),
    typedMeanwhile: (now) => new Map([...now, ['2:0', false], ['4:5', true]]),
  })
  assert.deepEqual([...edits], [['2:0', false], ['4:5', true]])
})

test('of a row changed during the apply only the fields that changed stay', async () => {
  interface Row { included?: boolean; level?: number; xy?: { x: number; y: number } }
  const kind = entryDraft<number, Row>()
  const { edits } = await saving({
    kind,
    first: new Map<number, Row>([[1, { included: true, level: 100, xy: { x: 0.3, y: 0.3 } }], [2, { level: 7 }]]),
    typedMeanwhile: (now) => new Map<number, Row>([...now, [1, { ...now.get(1), level: 120, xy: { x: 0.3, y: 0.3 } }]]),
  })
  assert.deepEqual([...edits], [[1, { level: 120 }]])
})

test('a list of a schedule changed during the save stays, an equal one goes', async () => {
  interface Schedule { points: { at: number }[]; days: string[] }
  const kind = fieldDraft<Schedule>()
  const { edits } = await saving<Partial<Schedule>>({
    kind,
    first: { points: [{ at: 480 }], days: ['mon'] },
    typedMeanwhile: () => ({ points: [{ at: 480 }, { at: 600 }], days: ['mon'] }),
  })
  assert.deepEqual(edits, { points: [{ at: 480 }, { at: 600 }] })
})

test('text typed on during the save stays', async () => {
  const typed = await saving({ kind: TEXT_DRAFT, first: 'rule 1', typedMeanwhile: () => 'rule 1, rule 2' })
  assert.equal(typed.edits, 'rule 1, rule 2')
  const still = await saving({ kind: TEXT_DRAFT, first: 'rule 1', typedMeanwhile: (now) => now })
  assert.equal(still.edits, null)
  assert.equal(TEXT_DRAFT.isEmpty(still.edits), true)
  assert.equal(TEXT_DRAFT.isEmpty(''), false)
})

test('a write that throws ends the sending and keeps the draft', async () => {
  let state = sending<string | null>({ edits: 'rule 1', sent: null })
  const end = (isWritten: boolean) => {
    state = ended(state, TEXT_DRAFT, isWritten)
  }
  await assert.rejects(sendDraft({ send: () => Promise.reject(new Error('503')), reload: async () => undefined, end }))
  assert.deepEqual(state, { edits: 'rule 1', sent: null })
})

test('an edit back to the value shown leaves no draft, but during a save it is an edit of its own', () => {
  const kind = entryDraft<string, boolean>()
  const shown = new Map([['1:0', false]])
  const pending = (edits: ReadonlyMap<string, boolean>) => new Map([...edits].filter(([key, value]) => shown.get(key) !== value))
  const ticked = edited({ edits: kind.none, sent: null }, new Map([['1:0', true]]), pending)
  assert.equal(edited(ticked, new Map([['1:0', false]]), pending).edits.size, 0)
  const meanwhile = edited(sending(ticked), new Map([['1:0', false]]), pending)
  assert.deepEqual([...ended(meanwhile, kind, true).edits], [['1:0', false]])
})
