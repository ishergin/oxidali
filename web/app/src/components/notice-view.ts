export type Tone = 'note' | 'warning' | 'error'

const LOOKS: Record<Tone, { class: string; role?: 'alert' }> = {
  note: { class: 'hintbox' },
  warning: { class: 'warnbar' },
  error: { class: 'errbar', role: 'alert' },
}

export const noticeLook = (tone: Tone) => LOOKS[tone]
