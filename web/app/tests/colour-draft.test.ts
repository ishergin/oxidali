import assert from 'node:assert/strict'
import test from 'node:test'

import { type ColourDraft, type RgbwafChannel, NO_COLOUR, colourHeld, colourToSend, isSetOpen, typedChannel, typing } from '../src/components/colour-draft.js'
import { BYTES, typedNumber } from '../src/typed.js'

const UNREAD = colourHeld({ rgb: null, waf: null }, false)
const AMBER = colourHeld({ rgb: { r: 200, g: 90, b: 10 }, waf: null }, false)

const typed = (draft: ColourDraft, channel: RgbwafChannel, raw: string, held = UNREAD) =>
  typedChannel(typing(draft), held, channel, typedNumber(raw, BYTES))

test('a refused channel sends no colour, neither black for an unread one nor the held one again', () => {
  for (const held of [UNREAD, AMBER]) {
    for (const raw of ['300', '', 'red']) {
      const draft = typed(NO_COLOUR, 'r', raw, held)
      assert.equal(colourToSend(draft, held, false), null, raw)
      assert.equal(isSetOpen(draft, held, false), false, raw)
    }
  }
})

test('a refused channel holds back the other typed ones until it is taken or given up', () => {
  const green = typed(NO_COLOUR, 'g', '120')
  const both = typed(green, 'r', '300')
  assert.equal(colourToSend(both, UNREAD, false), null)
  assert.deepEqual(colourToSend(typed(both, 'r', '30'), UNREAD, false), { color_mode: 'rgb', rgb: { r: 30, g: 120, b: 0 } })
  assert.deepEqual(colourToSend(typedChannel(both, UNREAD, 'r', null), UNREAD, false), { color_mode: 'rgb', rgb: { r: 0, g: 120, b: 0 } })
})

test('with nothing typed Set sends a colour that was read once more, and never one that was not', () => {
  assert.equal(isSetOpen(NO_COLOUR, UNREAD, false), false)
  assert.equal(colourToSend(NO_COLOUR, UNREAD, false), null)
  assert.deepEqual(colourToSend(NO_COLOUR, AMBER, false), { color_mode: 'rgb', rgb: { r: 200, g: 90, b: 10 } })
  const retyped = typedChannel(typing(NO_COLOUR), AMBER, 'r', null)
  assert.equal(isSetOpen(retyped, AMBER, false), true)
})

test('six channels of which three were read are not sent before one is typed', () => {
  const half = colourHeld({ rgb: { r: 200, g: 90, b: 10 }, waf: null }, true)
  const whole = colourHeld({ rgb: { r: 200, g: 90, b: 10 }, waf: { w: 5, a: 0, f: 0 } }, true)
  assert.equal(isSetOpen(NO_COLOUR, half, true), false)
  assert.deepEqual(colourToSend(NO_COLOUR, whole, true), { color_mode: 'rgbwaf', rgbwaf: { r: 200, g: 90, b: 10, w: 5, a: 0, f: 0 } })
})

test('Set is open from the first character, so one press takes the field and sends it', () => {
  assert.equal(isSetOpen(typing(NO_COLOUR), AMBER, false), true)
  assert.equal(colourToSend(typing(NO_COLOUR), AMBER, false), null)
  const draft = typed(NO_COLOUR, 'b', '0', AMBER)
  assert.equal(isSetOpen(draft, AMBER, false), true)
  assert.deepEqual(colourToSend(draft, AMBER, false), { color_mode: 'rgb', rgb: { r: 200, g: 90, b: 0 } })
})

test('a lamp of six channels is sent all six', () => {
  const draft = typed(NO_COLOUR, 'w', '255', AMBER)
  assert.deepEqual(colourToSend(draft, AMBER, true), { color_mode: 'rgbwaf', rgbwaf: { r: 200, g: 90, b: 10, w: 255, a: 0, f: 0 } })
})
