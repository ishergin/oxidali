export function lastWrites() {
  const last = new Map<string, object>()
  return (setting: string) => {
    const mine = {}
    last.set(setting, mine)
    return () => last.get(setting) === mine
  }
}
