const CODE_DIGITS = 3
const HEX = 16
const VALUE_TYPES: ReadonlySet<string> = new Set(['light_sensor', 'absolute_input'])

export function eventCode(info: number): string {
  return `code 0x${info.toString(HEX).toUpperCase().padStart(CODE_DIGITS, '0')}`
}

export function carriesInputValue(typeName: string | null): boolean {
  return typeName !== null && VALUE_TYPES.has(typeName)
}
