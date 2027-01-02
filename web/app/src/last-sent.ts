export interface Sent<T> {
  value: T
}

export interface SendLine<T> {
  base: (read: T) => T
  send: (value: T, write: (value: T) => Promise<unknown>) => Promise<void>
}

export function sendLine<T>(show: (sent: Sent<T> | null) => void): SendLine<T> {
  let last: Sent<T> | null = null
  const hold = (next: Sent<T> | null) => {
    last = next
    show(next)
  }
  return {
    base: (read) => (last === null ? read : last.value),
    send: async (value, write) => {
      const mine = { value }
      hold(mine)
      await write(value).catch(() => undefined)
      if (last === mine) hold(null)
    },
  }
}
