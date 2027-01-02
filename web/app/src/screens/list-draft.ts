export const NAME_MOST_BYTES = 64

export type NameProblem = 'empty' | 'long' | 'taken'

export const nameProblems = (thing: string): Readonly<Record<NameProblem, string>> => ({
  empty: `${thing} needs a name`,
  long: `the name is longer than ${NAME_MOST_BYTES} bytes`,
  taken: `there is ${thing} with this name`,
})

export function moved<Row, Held extends { rows: readonly Row[] }>(held: Held, index: number, by: -1 | 1): Held {
  const rows = [...held.rows]
  const [row] = rows.splice(index, 1)
  rows.splice(index + by, 0, row)
  return { ...held, rows }
}

const ROW_OF_FIELD = /^rows\[(\d+)\]/

export function rowOfField<Row>(field: string | undefined, rows: readonly Row[] | undefined): Row | undefined {
  return rows?.[Number(field?.match(ROW_OF_FIELD)?.[1] ?? -1)]
}
