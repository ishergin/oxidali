import assert from 'node:assert/strict'
import test from 'node:test'

import type { RulesParseResult } from '../src/api/types.js'
import { CHECK_FAILED, checked, checkingAgain, dryRunOf, NOT_CHECKED, verdictOf } from '../src/screens/rules-check.js'

const STORED = { diagnostic: null, rule_count: 2 }
const OK = { ok: true, rules: [{ name: 'a' }] } as unknown as RulesParseResult
const BAD = { error: 'parse_error', line: 2, column: 1, message: 'x' } as unknown as RulesParseResult

test('a check that failed is not the verdict of the text before it', () => {
  assert.equal(verdictOf(checked(OK), STORED).label, '✓ ok · 1 rule')
  assert.equal(verdictOf(checkingAgain(checked(OK)), STORED).label, '… checking')
  const failed = verdictOf(CHECK_FAILED, STORED)
  assert.equal(failed.label, 'not checked')
  assert.equal(failed.cls, '')
  assert.equal(CHECK_FAILED.result, null)
})

test('without a check the verdict is the one of the stored document', () => {
  assert.equal(verdictOf(NOT_CHECKED, STORED).label, '✓ 2 rules')
  assert.equal(verdictOf(NOT_CHECKED, { ...STORED, diagnostic: 'unknown lamp' }).label, '✗ document inactive')
  assert.equal(verdictOf(checked(BAD), STORED).label, '✗ parse error')
})

test('a dry run goes over the stored rule, so an unsaved text has none', () => {
  assert.equal(dryRunOf(true, 'a', ['a', 'b']).name, null)
  assert.match(dryRunOf(true, 'a', ['a', 'b']).why, /^Save first/)
  assert.equal(dryRunOf(false, 'b', ['a', 'b']).name, 'b')
  assert.equal(dryRunOf(false, null, ['a', 'b']).name, 'a')
  assert.equal(dryRunOf(false, 'gone', ['a']).name, 'a')
  assert.equal(dryRunOf(false, null, []).name, null)
})
