import type { KeyAddress, KeyTarget, Night, NightBegins, NightCause, NightHours, NightScope, NightSettings, NightTurned, NightWhere, Room, RoomRow, RoomVerb } from '../api/types.js'
import { pad2 } from '../format.js'
import { countsForItsRoom } from './company-view.js'
import { listText } from './room-keys-view.js'
import { type Column, refusedBy, sentence } from './rooms-view.js'

export type OwnNight = Extract<NightBegins, { begins: 'by_itself' }>

export const DARK_MINUTES = { min: 1, max: 30 }
export const QUIET_MINUTES = { min: 10, max: 240 }

const MOST_NAMED = 3
const HOURS_PER_DAY = 24

export interface NightAct {
  way: 'begin' | 'end'
  label: string
  where: NightWhere
}

export interface NightTold {
  title: string
  text: string
  acts: NightAct[]
}

export interface House {
  night: Night
  rooms: readonly Room[]
  holdsUp: (target: KeyTarget) => boolean | null
  keyName: (key: KeyAddress) => string
}

const BEGUN: Readonly<Record<NightCause, string>> = {
  dark: '',
  late: '',
  restart: '',
  other_controller: '',
  key: ', begun by hand',
  screen: ', begun by hand',
  rule: ', begun by a rule',
  home_assistant: ', begun from Home Assistant',
}

function whyItCame({ by, key }: NightTurned, keyName: House['keyName']): string {
  switch (by) {
    case 'dark':
      return 'The last lamp had gone off.'
    case 'late':
      return 'It came at the latest hour.'
    case 'restart':
      return 'The controller started after the latest hour.'
    case 'other_controller':
      return 'The other controller of the pair said so.'
    case 'key':
      return key ? `Key ${keyName(key)}.` : ''
    case 'screen':
    case 'rule':
    case 'home_assistant':
      return ''
  }
}

function endedText(ended: NightTurned | null, keyName: House['keyName']): string {
  const at = ended?.at ? ` at ${ended.at}` : ''
  switch (ended?.by) {
    case 'key':
      return `The night was ended by hand${at} with ${ended.key ? `the key ${keyName(ended.key)}` : 'a key'}.`
    case 'screen':
      return `The night was ended by hand${at} on this page.`
    case 'rule':
      return `The night was ended${at} by a rule.`
    case 'home_assistant':
      return `The night was ended${at} from Home Assistant.`
    case 'other_controller':
      return 'The night was ended on the other controller of the pair.'
    default:
      return `The night was ended${at}.`
  }
}

const since = (at: string | null | undefined) => (at ? ` since ${at}` : '')
const spaced = (...parts: string[]) => parts.filter(Boolean).join(' ')

function common<T>(values: readonly T[]): T | null {
  const [first] = values
  return first !== undefined && values.every((value) => JSON.stringify(value) === JSON.stringify(first)) ? first : null
}

const scopesOf = (night: Night, ids: readonly number[]) => night.by_room.filter(({ room_id }) => ids.includes(room_id))

const NO_CLOCK = 'The clock is not set, so nothing begins or ends it by itself.'

function everywhereTold({ night, keyName }: House): NightTold {
  const scopes = scopesOf(night, night.rooms)
  const begun = night.house.begun ?? common(scopes.map((scope) => scope.begun))
  const until = common(scopes.map((scope) => scope.until))
  const ends = until ? `Ends at ${until}.` : 'Ends in each room at its own time.'
  return {
    title: `Night${since(begun?.at)}${begun ? BEGUN[begun.by] : ''}`,
    text: spaced(begun ? whyItCame(begun, keyName) : '', night.clock_is_set ? ends : NO_CLOCK),
    acts: [{ way: 'end', label: 'End the night now', where: { scope: 'rooms', room_ids: night.rooms } }],
  }
}

const counted = (count: number, one: string) => `${count} ${one}${count === 1 ? '' : 's'}`

export const litRows = (room: Room, isLit: House['holdsUp']) => room.rows.filter(({ target }) => isLit(target) === true)

export function litText(rooms: readonly Room[], isLit: House['holdsUp']): string | null {
  const lit = rooms
    .map((room) => ({ name: room.name, count: litRows(room, isLit).filter((row) => !row.nightlight && countsForItsRoom(row, rooms, isLit)).length }))
    .filter(({ count }) => count > 0)
  if (lit.length === 0) return null
  if (lit.length > MOST_NAMED) return `${counted(lit.reduce((sum, { count }) => sum + count, 0), 'light')} in ${lit.length} rooms`
  return lit.map(({ name, count }) => `${name}, ${counted(count, 'light')}`).join('; ')
}

const named = (rooms: readonly Room[]) => (rooms.length > MOST_NAMED ? `${rooms.length} rooms` : listText(rooms.map(({ name }) => name)))

const WAITS = {
  house: { lit: 'The night waits for', comes: 'Night at', dark: 'The night comes once', or: 'or at' },
  rest: { lit: 'The rest of the house waits for', comes: 'Night in the rest of it at', dark: 'The rest of the house waits until', or: 'or until' },
}

function nobodyIsOn(rooms: readonly Room[], holdsUp: House['holdsUp']): string {
  const rows = rooms.flatMap((room) => room.rows)
  const who = rows.some(({ target, nightlight }) => nightlight && holdsUp(target) === true) ? 'No lamp but a nightlight' : 'No lamp'
  const isKnown = rows.every(({ target, nightlight }) => nightlight || holdsUp(target) !== null)
  return `${who} is ${isKnown ? '' : 'known to be '}on.`
}

function whatItWaitsFor({ night, rooms, holdsUp }: House, part: keyof typeof WAITS): string {
  const { house, settings } = night
  const says = WAITS[part]
  if (house.comes_at) return `The house went dark at ${house.dark_since}. ${says.comes} ${house.comes_at}.`
  const from = countsFrom(settings)
  const lit = litText(rooms, holdsUp)
  if (lit) return `${says.lit} the last lamp to go off after ${from}. Lit: ${lit}.`
  const latest = house.latest_at ? `, ${says.or} ${house.latest_at} if no key is pressed` : ''
  return `${nobodyIsOn(rooms, holdsUp)} ${says.dark} one has been on and gone off after ${from}${latest}.`
}

function roomsAwake({ night, rooms }: House): { keeping: Room[]; waiting: Room[] } {
  const over = new Set(night.by_room.filter((scope) => scope.usual_until_evening).map(({ room_id }) => room_id))
  const awake = rooms.filter(({ id }) => !night.rooms.includes(id))
  return { keeping: awake.filter(({ id }) => over.has(id)), waiting: awake.filter(({ id }) => !over.has(id)) }
}

const agrees = (rooms: readonly Room[], one: string, many: string) => (rooms.length > 1 ? many : one)

function keptTold(house: House): string {
  const { keeping } = roomsAwake(house)
  return keeping.length > 0 ? `${named(keeping)} ${agrees(keeping, 'keeps', 'keep')} the usual light until the next evening.` : ''
}

const whoWaits = (house: House, part: keyof typeof WAITS) => spaced(whatItWaitsFor(house, part), keptTold(house))

function mayStillSleep(house: House): Room[] {
  const { waiting } = roomsAwake(house)
  return house.night.house.usual_until_evening ? waiting.filter(({ night }) => night.begins === 'by_itself') : waiting
}

const aloneTold = (rooms: readonly Room[]) => `${named(rooms)} can still fall asleep by ${agrees(rooms, 'itself', 'themselves')}.`

function restTold(house: House): string {
  if (!house.night.clock_is_set) return NO_CLOCK
  const left = mayStillSleep(house)
  if (left.length === 0) return 'The rest of the house keeps the usual light until the next evening.'
  return house.night.house.usual_until_evening ? spaced(keptTold(house), aloneTold(left)) : whoWaits(house, 'rest')
}

const END_THERE = ['', 'End it there', 'End it in these two']

function partlyTold(house: House): NightTold {
  const { night, rooms } = house
  const begun = common(scopesOf(night, night.rooms).map((scope) => scope.begun?.at ?? null))
  return {
    title: `Night in ${named(rooms.filter(({ id }) => night.rooms.includes(id)))}${since(begun)}`,
    text: restTold(house),
    acts: [
      { way: 'begin', label: 'Begin it everywhere now', where: { scope: 'house' } },
      { way: 'end', label: END_THERE[night.rooms.length] ?? 'End it in these rooms', where: { scope: 'rooms', room_ids: night.rooms } },
    ],
  }
}

function usualTold(house: House): NightTold {
  const { night, rooms, keyName } = house
  const acts: NightAct[] = [{ way: 'begin', label: 'Begin the night now', where: { scope: 'house' } }]
  if (!night.clock_is_set) {
    return {
      title: 'Usual light, the clock is not set',
      text: 'Without the time the night does not begin by itself. A key, Home Assistant, a rule and this button still begin it, and only they end it.',
      acts,
    }
  }
  const left = mayStillSleep(house)
  if (rooms.length > 0 && left.length === 0) return { title: 'Usual light until the next evening', text: endedText(night.house_ended, keyName), acts }
  if (night.house.usual_until_evening) return { title: 'Usual light', text: spaced(endedText(night.house_ended, keyName), aloneTold(left)), acts }
  return { title: 'Usual light', text: whoWaits(house, 'house'), acts }
}

export const EVERYBODY_LEFT = 'Everybody has left: a sensor lights nothing until a key is pressed.'

function turnedTold(house: House): NightTold {
  if (house.night.everywhere) return everywhereTold(house)
  return house.night.rooms.length > 0 ? partlyTold(house) : usualTold(house)
}

export function nightTold(house: House): NightTold {
  const told = turnedTold(house)
  const isLeft = house.night.everybody_left && house.rooms.some(({ sensors }) => sensors.length > 0)
  return isLeft ? { ...told, text: spaced(told.text, EVERYBODY_LEFT) } : told
}

export function columnInForce(night: Night | null, rooms: readonly Room[]): Column | null {
  const dark = rooms.filter(({ id }) => night?.rooms.includes(id)).length
  if (night === null || (dark > 0 && dark < rooms.length)) return null
  return dark > 0 ? 'night' : 'usual'
}

export const columnOf = (night: Night, id: number): Column => (night.rooms.includes(id) ? 'night' : 'usual')

export function roomNow(night: Night, id: number): string {
  const scope: NightScope | undefined = night.by_room.find(({ room_id }) => room_id === id)
  if (night.rooms.includes(id)) return `night${since(scope?.begun?.at)}${scope?.until ? `, until ${scope.until}` : ''}`
  if (scope?.usual_until_evening) return 'usual light until the next evening'
  return scope?.comes_at ? `usual light, night at ${scope.comes_at}` : 'usual light'
}

export const leadersOf = (rooms: readonly Room[], id: number) => rooms.filter(({ night }) => night.begins === 'by_itself' && night.takes_along.includes(id))

export const orList = (names: readonly string[]) => names.join(' or ')

export function nightNote(room: Room, rooms: readonly Room[]): string | null {
  if (room.night.begins === 'by_itself') return 'night by itself'
  const leaders = leadersOf(rooms, room.id)
  return leaders.length > 0 ? `night with ${orList(leaders.map(({ name }) => name))}` : null
}

export const BY_ITSELF: OwnNight = { begins: 'by_itself', key: null, hours: null, dark_minutes: null, takes_along: [] }

export function begins(way: NightBegins['begins'], held: NightBegins): NightBegins {
  if (way === 'with_the_house') return { begins: way }
  return held.begins === way ? held : BY_ITSELF
}

export const mayTakeAlong = (rooms: readonly Room[], own: Room) => rooms.filter(({ id, night }) => id !== own.id && night.begins === 'with_the_house')

export const ANY_KEY = 'any'

const PUTS_OUT: ReadonlySet<RoomVerb> = new Set(['toggle', 'off'])

export const keyCode = ({ adapter_id, short_address, instance, gesture }: KeyAddress) => [adapter_id, short_address, instance, gesture].join('/')

export type KeyPlight = 'puts_out' | 'begins_it' | 'only_lights' | 'gone'

export interface EveningKey {
  code: string
  key: KeyAddress
  plight: KeyPlight
}

export function eveningKeys(keys: Room['keys'], chosen: KeyAddress | null): EveningKey[] {
  const leading = keys
    .filter(({ verb }) => PUTS_OUT.has(verb))
    .map(({ adapter_id, short_address, instance, gesture }) => ({ adapter_id, short_address, instance, gesture }))
    .map((key): EveningKey => ({ code: keyCode(key), key, plight: 'puts_out' }))
  const isListed = chosen === null || leading.some(({ code }) => code === keyCode(chosen))
  if (isListed) return leading
  const verb = keys.find((key) => keyCode(key) === keyCode(chosen))?.verb
  return [{ code: keyCode(chosen), key: chosen, plight: verb === undefined ? 'gone' : verb === 'good_night' ? 'begins_it' : 'only_lights' }, ...leading]
}

export function hoursText({ not_before, at_latest, until_weekday, until_weekend }: NightHours): string {
  return `${not_before} to ${at_latest}, until ${until_weekday}${until_weekend === until_weekday ? '' : ` or ${until_weekend}`}`
}

export function countsFrom({ not_before }: NightHours): string {
  const [hour, minute] = not_before.split(':')
  return `${pad2((Number(hour) + HOURS_PER_DAY - 1) % HOURS_PER_DAY)}:${minute}`
}

export const hoursOf = ({ not_before, at_latest, until_weekday, until_weekend }: NightHours): NightHours => ({ not_before, at_latest, until_weekday, until_weekend })

export const nightlightsOf = (room: Room): RoomRow[] => room.rows.filter((row) => row.nightlight)

export interface SettingsEdit {
  base: NightSettings
  draft: NightSettings
}

const sameSettings = (a: NightSettings, b: NightSettings) => JSON.stringify({ ...a, revision: 0 }) === JSON.stringify({ ...b, revision: 0 })

export function withSettings(edit: SettingsEdit | null, held: NightSettings, part: Partial<NightSettings>): SettingsEdit | null {
  const base = edit?.base ?? held
  const draft = { ...(edit?.draft ?? held), ...part }
  return sameSettings(base, draft) ? null : { base, draft }
}

export function settingsToSave(edit: SettingsEdit | null, held: NightSettings): SettingsEdit | null {
  return edit !== null && held.revision !== edit.base.revision && sameSettings(held, edit.draft) ? null : edit
}

const TABLE_UNREADABLE = 'The controller cannot read the rooms now. Try again in a moment.'
const ROOM_IS_GONE = 'This room is not there any more.'

export function turnRefusal(code: string, body: unknown): string | null {
  const { field } = (body ?? {}) as { field?: string }
  if (code === 'store_failed') return TABLE_UNREADABLE
  if (field?.startsWith('room_id')) return ROOM_IS_GONE
  const why = refusedBy(code)
  return why && sentence(why)
}
