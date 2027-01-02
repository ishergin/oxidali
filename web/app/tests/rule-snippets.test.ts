import assert from 'node:assert/strict'
import test from 'node:test'

import { SNIPPETS } from '../src/rule-snippets.js'

const PLAIN = /^[\x20-\x7e\n]+$/

test('a snippet is written in the language of the product', () => {
  for (const { label, code } of SNIPPETS) assert.match(`${label}\n${code}`, PLAIN, label)
})

test('all snippets together are one document: no name of a rule comes twice', () => {
  const names = SNIPPETS.flatMap(({ code }) => [...code.matchAll(/^(?:rule|def) "([^"]+)"/gm)].map(([, name]) => name))
  assert.equal(names.length, 14)
  assert.equal(new Set(names).size, names.length)
})
