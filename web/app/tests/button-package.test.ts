import assert from 'node:assert/strict'
import test from 'node:test'

import { contentOf, crc32, FILE_BYTES_MAX, NOT_A_PACKAGE, packageBytes, PART_BYTES, partsOf } from '../src/screens/button-package.js'

const NOTES = ['2026-12-23 Release 1.1', 'DB4B DALI button', '-'.repeat(20)]
const file = (...blocks: string[]) => [...NOTES, ...blocks, ''].join('\n')

test('the blocks of a file follow each other without its notes and numbers', () => {
  const read = packageBytes(file('000000 3D00', '000001 00FF', '000002 a1'))
  assert.deepEqual([...read], [0x3d, 0, 0, 0xff, 0xa1])
  assert.deepEqual([...packageBytes(file('000000 3D00').replaceAll('\n', '\r\n'))], [0x3d, 0])
})

test('a missing, a repeated and an unreadable block are named', () => {
  assert.throws(() => packageBytes(file('000000 3D', '000002 00')), /block 1/)
  assert.throws(() => packageBytes(file('000000 3D', '000000 3D')), /block 1/)
  assert.throws(() => packageBytes(file('000000 3D', '000001 0')), /block 1/)
  assert.throws(() => packageBytes(file('000000 3G')), /block 0/)
})

test('a file without blocks is not taken for a package', () => {
  assert.throws(() => packageBytes('000000 3D00\n'), new Error(NOT_A_PACKAGE))
  assert.throws(() => packageBytes(file()), new Error(NOT_A_PACKAGE))
})

test('a file too large for a package is refused before it is read', async () => {
  const text = () => Promise.resolve(file('000000 3D00'))
  assert.deepEqual([...(await contentOf({ size: FILE_BYTES_MAX, text }))], [0x3d, 0])
  const unread = () => assert.fail('the file was read')
  await assert.rejects(contentOf({ size: FILE_BYTES_MAX + 1, text: unread }), new Error(NOT_A_PACKAGE))
})

test('the checksum is the one the controller counts', () => {
  assert.equal(crc32(new TextEncoder().encode('123456789')), 0xcbf43926)
})

test('the parts are full but the last', () => {
  const bytes = new Uint8Array(PART_BYTES + 3).fill(7)
  assert.deepEqual(partsOf(bytes).map((part) => part.length), [PART_BYTES, 3])
  assert.deepEqual(partsOf(bytes.subarray(3)).map((part) => part.length), [PART_BYTES])
})
