import assert from 'node:assert/strict'
import test from 'node:test'

import {
  CHANNELS,
  type ColourChannel,
  type Picks,
  TIMING_FIELDS,
  allPicked,
  CHANNEL_LEVELS,
  colourChannel,
  colourCss,
  cyclesText,
  decodeTiming,
  dutyText,
  encodeTiming,
  periodText,
  channelLabel,
  steady,
  timingOptions,
  timingText,
  withColourChannel,
  withPicks,
  withoutPick,
} from '../src/screens/feedback-view.js'

test('the byte splits into the three fields 332 Table 2 names', () => {
  assert.deepEqual(decodeTiming(0x00), { duty: 0, period: 0, cycles: 0 })
  assert.deepEqual(decodeTiming(0xff), { duty: 7, period: 7, cycles: 3 })
  assert.deepEqual(decodeTiming(0b11_010_100), { duty: 4, period: 2, cycles: 3 })
})

test('encoding puts each field back where the standard reads it', () => {
  for (let byte = 0; byte < 256; byte += 1) {
    assert.equal(encodeTiming(decodeTiming(byte)), byte, `byte ${byte}`)
  }
})

test('a period counts from half a second, a duty cycle from one eighth', () => {
  assert.equal(periodText(0), '0.5 s')
  assert.equal(periodText(7), '4.0 s')
  assert.equal(dutyText(0), '1/8')
  assert.equal(dutyText(7), '8/8')
})

test('cycles are counted, and three means it never stops', () => {
  assert.equal(cyclesText(0), 'one cycle')
  assert.equal(cyclesText(1), '2 cycles')
  assert.equal(cyclesText(2), '3 cycles')
  assert.equal(cyclesText(3), 'endless')
})

test('a full duty cycle that never ends is not a blink but a steady light', () => {
  assert.equal(steady({ duty: 7, period: 0, cycles: 3 }), true)
  assert.equal(steady({ duty: 7, period: 0, cycles: 2 }), false)
  assert.equal(steady({ duty: 6, period: 0, cycles: 3 }), false)
  assert.equal(timingText(0b11_000_111), 'steady')
  assert.equal(timingText(0b01_001_011), '1.0 s · 4/8 · 2 cycles')
})

test('a colour byte holds red lowest and blue highest, two bits each', () => {
  assert.equal(colourChannel(0b11_00_00, 'b'), 3)
  assert.equal(colourChannel(0b00_11_00, 'g'), 3)
  assert.equal(colourChannel(0b00_00_11, 'r'), 3)
  assert.equal(colourChannel(0b01_10_11, 'b'), 1)
  assert.equal(colourChannel(0b01_10_11, 'g'), 2)
  assert.equal(colourChannel(0b01_10_11, 'r'), 3)
})

test('setting one channel leaves the other two where they were', () => {
  for (const channel of CHANNELS) {
    for (const value of CHANNEL_LEVELS) {
      const next = withColourChannel(0b10_01_11, channel, value)
      assert.equal(colourChannel(next, channel), value)
      for (const other of CHANNELS.filter((c) => c !== channel)) {
        assert.equal(colourChannel(next, other), colourChannel(0b10_01_11, other), `${channel}/${other}`)
      }
    }
  }
})

test('the two bits above the channels are ignored, not carried', () => {
  assert.equal(withColourChannel(0b11_11_11_11, 'r', 0), 0b00_11_11_00)
  assert.equal(withColourChannel(0b10_00_00_11, 'g', 2), 0b00_00_10_11)
  assert.equal(colourCss(0b11_00_00_11), 'rgb(255, 0, 0)')
  assert.equal(colourCss(0b11_00_00_00), 'transparent')
})

test('a channel is lit against the strongest of the three, and nothing is no colour', () => {
  assert.equal(colourCss(0b00_00_11), 'rgb(255, 0, 0)')
  assert.equal(colourCss(0b11_00_00), 'rgb(0, 0, 255)')
  assert.equal(colourCss(0b01_01_01), 'rgb(255, 255, 255)')
  assert.equal(colourCss(0b00_01_11), 'rgb(255, 85, 0)')
  assert.equal(colourCss(0), 'transparent')
  assert.equal(colourCss(64), 'transparent')
  assert.equal(colourCss(null), 'transparent')
})

test('every field offers exactly the values its bits can hold', () => {
  assert.deepEqual(
    timingOptions('period').map(([v]) => v),
    [0, 1, 2, 3, 4, 5, 6, 7],
  )
  assert.deepEqual(
    timingOptions('duty').map(([v]) => v),
    [0, 1, 2, 3, 4, 5, 6, 7],
  )
  assert.deepEqual(
    timingOptions('cycles').map(([, label]) => label),
    ['one cycle', '2 cycles', '3 cycles', 'endless'],
  )
  assert.deepEqual(CHANNEL_LEVELS, [0, 1, 2, 3])
})

test('a channel level names its channel, so six of them stay apart', () => {
  assert.equal(channelLabel('r', 3), 'R3')
  assert.equal(channelLabel('g', 0), 'G0')
  assert.equal(channelLabel('b', 2), 'B2')
})

test('a byte nothing has read is held until every field of it is chosen', () => {
  assert.equal(allPicked(CHANNELS, {}), false)
  assert.equal(allPicked(CHANNELS, { r: 3, g: 0 }), false)
  assert.equal(allPicked(CHANNELS, { r: 3, g: 0, b: 0 }), true)
  assert.equal(allPicked(TIMING_FIELDS, { period: 1, duty: 3 }), false)
  assert.equal(allPicked(TIMING_FIELDS, { period: 1, duty: 3, cycles: 1 }), true)
})

test('the held picks compose the one byte that is then sent, in any order', () => {
  assert.equal(withPicks({ r: 3, g: 2, b: 1 }, withColourChannel), 0b01_10_11)
  assert.equal(withPicks({ b: 1, r: 3, g: 2 }, withColourChannel), 0b01_10_11)
  const timing = withPicks({ period: 1, duty: 3, cycles: 1 }, (byte, field, value) =>
    encodeTiming({ ...decodeTiming(byte), [field]: value }),
  )
  assert.equal(timing, 0b01_001_011)
  assert.equal(timingText(timing), '1.0 s · 4/8 · 2 cycles')
})

test('a pick taken back is a pick no longer held', () => {
  const held: Picks<ColourChannel> = { r: 3, g: 2 }
  assert.deepEqual(withoutPick(held, 'g'), { r: 3 })
  assert.deepEqual(withoutPick({ r: 3 } as Picks<ColourChannel>, 'g'), { r: 3 })
  const full: Picks<ColourChannel> = { r: 3, g: 2, b: 1 }
  assert.equal(allPicked(CHANNELS, withoutPick<ColourChannel>(full, 'b')), false)
})
