export interface Later {
  after: (ms: number, call: () => void) => void
  forget: () => void
}

export function later(): Later {
  const waiting = new Set<ReturnType<typeof setTimeout>>()
  let isLeft = false
  return {
    after: (ms, call) => {
      if (isLeft) return
      const timer = setTimeout(() => {
        waiting.delete(timer)
        call()
      }, ms)
      waiting.add(timer)
    },
    forget: () => {
      isLeft = true
      for (const timer of waiting) clearTimeout(timer)
      waiting.clear()
    },
  }
}
