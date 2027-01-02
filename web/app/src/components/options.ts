export type Choice<T> = readonly [value: T, text: string]

export interface Option<T> {
  value: T
  label: string
  off?: boolean
}

export interface OptionGroup<T> {
  label: string
  options: readonly Option<T>[]
}

export const FOLLOWING: readonly Choice<boolean>[] = [
  [true, 'Follow'],
  [false, 'Manual'],
]

export const optionCode = (value: unknown): string => JSON.stringify(value) ?? ''

export const choicesOf = <T>(options: readonly Option<T>[]): Choice<T>[] => options.map(({ value, label }) => [value, label])

export function valueOf<T>(code: string, choices: readonly Choice<T>[], groups: readonly OptionGroup<T>[]): { value: T } | null {
  const offered = [...choices.map(([value]) => value), ...groups.flatMap(({ options }) => options.map(({ value }) => value))]
  const at = offered.findIndex((value) => optionCode(value) === code)
  return at < 0 ? null : { value: offered[at] }
}
