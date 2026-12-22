import assert from 'node:assert/strict'
import test from 'node:test'

import { inputLink, silentInputs } from '../src/screens/input-link.js'

const panel = { link: null, present: true }
const unseen = { link: null, present: false }
const button = { link: 'present' as const, present: true }

test('a button is what its own queries say, whatever the last scan saw', () => {
  assert.equal(inputLink({ link: 'not_answering', present: true }), 'not_answering')
  assert.equal(inputLink({ link: 'paused', present: false }), 'paused')
  assert.equal(inputLink({ link: 'present', present: false }), 'present')
})

test('any other input was seen or was not: nobody asks it between scans', () => {
  assert.equal(inputLink(panel), 'present')
  assert.equal(inputLink(unseen), 'not_seen')
})

test('the heading counts silent buttons and unseen inputs apart, and no button nobody asks', () => {
  assert.equal(silentInputs([panel, button]), '')
  assert.equal(silentInputs([panel, unseen, unseen]), ' · 2 not seen')
  const paused = { ...button, link: 'paused' as const, present: false }
  const fresh = { ...button, link: 'unknown' as const, present: false }
  assert.equal(silentInputs([unseen, paused, fresh, { ...button, link: 'not_answering' as const }]), ' · 1 not answering · 1 not seen')
})
