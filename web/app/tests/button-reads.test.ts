import assert from 'node:assert/strict'
import test from 'node:test'

import type { InputButton } from '../src/api/types.js'
import { NO_BUTTONS, readButtons } from '../src/screens/button-reads.js'

function button(serial: string): InputButton {
  return {
    identity: { gtin: null, firmware: '1.0', serial, hardware: null },
    port_mode: 'four_keys',
    generation: 1, changed_elsewhere: false,
    presence: { link: 'present', paused_by: null, fallback_armed: true, controllers_group: 31 },
  }
}

const old = button('OLD')
const fresh = button('NEW')
const current = () => false
const refuse = (status: number) => () => Promise.reject(Object.assign(new Error('refused'), { status }))

test('each address is asked and answers for itself', async () => {
  const read = await readButtons([2, 5], NO_BUTTONS, async (short) => (short === 2 ? old : fresh), current)
  assert.deepEqual([...read], [[2, old], [5, fresh]])
})

test('a refused or lost read keeps what was known', async () => {
  const held = new Map([[2, old]])
  assert.deepEqual([...(await readButtons([2], held, refuse(503), current))], [[2, old]])
  assert.deepEqual([...(await readButtons([2], held, () => Promise.reject(new TypeError('offline')), current))], [[2, old]])
})

test('a device that is no longer a button is dropped', async () => {
  const read = await readButtons([2], new Map([[2, old]]), refuse(404), current)
  assert.deepEqual([...read], [])
})

test('a superseded round stops asking', async () => {
  const asked: number[] = []
  const ask = async (short: number) => {
    asked.push(short)
    return fresh
  }
  await readButtons([2, 5, 7], NO_BUTTONS, ask, () => asked.length > 0)
  assert.deepEqual(asked, [2])
})
