import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const STYLES = readFileSync('src/app.css', 'utf8')
const TOKENS = /^(?::root|\[data-theme)[^{]*\{[^}]*\}/gm
const PAINTED = /#[0-9a-f]{6}\b|rgba?\([^)]*\)/gi

const channels = (colour: string) =>
  colour.startsWith('#')
    ? [1, 3, 5].map((at) => Number.parseInt(colour.slice(at, at + 2), 16)).join()
    : (colour.match(/[\d.]+/g) ?? []).slice(0, 3).join()

test('a colour of one theme is written once, among the tokens, so the other theme has its own', () => {
  const tokens = (STYLES.match(TOKENS) ?? []).join('\n')
  const themed = new Set((tokens.match(PAINTED) ?? []).map(channels))
  assert.ok(themed.size > 20)
  const byHand = (STYLES.replace(TOKENS, '').match(PAINTED) ?? []).filter((colour) => themed.has(channels(colour)))
  assert.deepEqual(byHand, [])
})
