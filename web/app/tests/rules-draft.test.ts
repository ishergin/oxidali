import assert from 'node:assert/strict'
import test from 'node:test'

import { isOvertaken, onBase, type PutOutcome, putOnBase, RULES_DRAFT, rulesToSave, typedRules } from '../src/screens/rules-draft.js'

const STORED = { revision: 7, source: 'rule "a" {}' }
const typed = typedRules(null, 'rule "b" {}', STORED)

test('a switched rule moves the revision under an open draft, and nobody else was there', () => {
  const switched = { ...STORED, revision: 8 }
  assert.equal(isOvertaken(typed, switched, false), false)
  const moved = rulesToSave(typed, switched)
  assert.deepEqual(moved, { text: 'rule "b" {}', base: switched })
  assert.deepEqual(typedRules(moved, 'rule "c" {}', { revision: 9, source: 'theirs' }).base, switched)
})

test('another text saved meanwhile is told, and the draft stays on the text it was built on', () => {
  const theirs = { revision: 8, source: 'rule "theirs" {}' }
  assert.equal(isOvertaken(typed, theirs, false), true)
  assert.deepEqual(rulesToSave(typed, theirs), typed)
  assert.equal(isOvertaken(onBase(typed, theirs), theirs, false), false)
  assert.equal(isOvertaken(null, theirs, false), false)
})

test('a read older than the base changes nothing', () => {
  const ahead = onBase(typed, { revision: 9, source: 'rule "theirs" {}' })
  assert.equal(isOvertaken(ahead, STORED, false), false)
  assert.deepEqual(rulesToSave(ahead, STORED), ahead)
  assert.deepEqual(rulesToSave(typed, { ...STORED, revision: 6 }), typed)
})

test('a draft typed back to the stored text is no draft', () => {
  assert.equal(rulesToSave(typedRules(typed, STORED.source, STORED), STORED), null)
})

test('text typed during the save goes on from the text that was saved', () => {
  const longer = typedRules(typed, 'rule "b" {} rule "c" {}', STORED)
  const left = RULES_DRAFT.settled(longer, typed)
  const saved = { revision: 8, source: 'rule "b" {}' }
  assert.equal(isOvertaken(left, saved, false), false)
  assert.deepEqual(rulesToSave(left, saved), { text: 'rule "b" {} rule "c" {}', base: saved })
  assert.equal(RULES_DRAFT.settled(typed, typed), null)
})

test('while its own save ends, nobody is said to have saved over it', () => {
  const own = { revision: 8, source: typed.text }
  assert.equal(isOvertaken(typed, own, true), false)
  assert.equal(isOvertaken(typed, own, false), true)
})

async function saving(answers: PutOutcome[], latest = STORED) {
  const revisions: number[] = []
  const outcome = await putOnBase(STORED, {
    put: async (revision) => {
      revisions.push(revision)
      return answers[revisions.length - 1]
    },
    read: async () => latest,
  })
  return { outcome, revisions }
}

test('a save refused for the revision alone is sent again on the fresh one', async () => {
  const switched = { ...STORED, revision: 8 }
  assert.deepEqual(await saving(['conflict', 'saved'], switched), { outcome: 'saved', revisions: [7, 8] })
  assert.deepEqual(await saving(['conflict', 'conflict'], switched), { outcome: 'conflict', revisions: [7, 8] })
})

test('a save over another text is refused, and one that failed otherwise is not repeated', async () => {
  const theirs = { revision: 8, source: 'rule "theirs" {}' }
  assert.deepEqual(await saving(['conflict', 'saved'], theirs), { outcome: 'conflict', revisions: [7] })
  assert.deepEqual(await saving(['failed', 'saved']), { outcome: 'failed', revisions: [7] })
  assert.deepEqual(await saving(['saved']), { outcome: 'saved', revisions: [7] })
})
