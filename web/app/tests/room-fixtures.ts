import type { BySensor, Room, RoomRow } from '../src/api/types.js'

const BY_SENSOR: BySensor = { usual: 'after_sunset', night: 'always', usual_hold_s: 1800, night_hold_s: 120, half_light_s: 10 }

export const UNSENSED: Pick<Room, 'sensors' | 'by_sensor' | 'only_colour_from'> = { sensors: [], by_sensor: BY_SENSOR, only_colour_from: [] }

export const ALONE: Pick<RoomRow, 'comes_on_with' | 'usual_by_hcl'> = { comes_on_with: { own: true, others: [] }, usual_by_hcl: false }
