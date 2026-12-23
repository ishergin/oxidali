const SEPARATOR = '-'.repeat(20)
const BLOCK_LINE = /^([0-9A-F]{6}) ((?:[0-9A-F]{2})+)$/i
const CRC32 = 0xedb88320
const BYTE_BITS = 8

export const PART_BYTES = 16 * 1024

export const FILE_BYTES_MAX = 256 * 1024

export const NOT_A_PACKAGE = 'This is not a firmware file for a DALI button.'

export async function contentOf(file: Pick<File, 'size' | 'text'>): Promise<Uint8Array<ArrayBuffer>> {
  if (file.size > FILE_BYTES_MAX) throw new Error(NOT_A_PACKAGE)
  return packageBytes(await file.text())
}

function blockOf(line: string, expected: number): number[] {
  const [, number, data] = BLOCK_LINE.exec(line) ?? []
  if (data === undefined || Number.parseInt(number, 16) !== expected) {
    throw new Error(`The file is damaged at block ${expected}.`)
  }
  return (data.match(/../g) ?? []).map((byte) => Number.parseInt(byte, 16))
}

export function packageBytes(text: string): Uint8Array<ArrayBuffer> {
  const lines = text.split(/\r?\n/)
  const start = lines.indexOf(SEPARATOR)
  const blocks = start < 0 ? [] : lines.slice(start + 1).filter((line) => line !== '')
  if (blocks.length === 0) throw new Error(NOT_A_PACKAGE)
  return new Uint8Array(blocks.flatMap(blockOf))
}

export function crc32(bytes: Uint8Array): number {
  let crc = ~0
  for (const byte of bytes) {
    crc ^= byte
    for (let bit = 0; bit < BYTE_BITS; bit++) crc = (crc >>> 1) ^ (CRC32 & -(crc & 1))
  }
  return ~crc >>> 0
}

export function partsOf(bytes: Uint8Array<ArrayBuffer>): Uint8Array<ArrayBuffer>[] {
  const parts = []
  for (let at = 0; at < bytes.length; at += PART_BYTES) parts.push(bytes.subarray(at, at + PART_BYTES))
  return parts
}
