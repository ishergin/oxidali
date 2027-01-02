const TIME = /^\d{2}:\d{2}$/

export const typedTime = (raw: string): string | null => (TIME.test(raw) ? raw : null)
