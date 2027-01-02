import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

import type { ButtonDeed, ButtonStep, KeyAction, KeyRow, KeyTarget } from '../src/api/types.js'
import { oneWayAction } from '../src/screens/key-dims.js'
import {
  DEFAULT_MIREK,
  type KeyNames,
  WHITE,
  actionText,
  aloneSentence,
  aloneSummary,
  aloneText,
  burns,
  deedOf,
  deedTargets,
  deedText,
  heardText,
  isLit,
  keysDoingLess,
  kelvinOf,
  keyCells,
  linePlight,
  mirekOf,
  onlyAlone,
  isLastCommand,
  ownRows,
  powerForTheNight,
  simpleOf,
  standInText,
  targetsText,
  turnDeed,
  turnOf,
  workSentence,
  workText,
} from '../src/screens/key-view.js'

const names: KeyNames = {
  lamps: new Map([[1, 'floor lamp']]),
  shorts: new Map([[20, 'floor lamp']]),
  groups: new Map([[3, 'kitchen']]),
  scenes: new Map([[4, 'evening']]),
  channels: new Map([[2, 'hall']]),
  rooms: new Map([[1, 'bedroom']]),
  masters: new Map([[2, 'ground floor']]),
}

const row = (part: Partial<KeyRow>): KeyRow => ({
  instance: 0,
  gesture: 'short_press',
  action: { kind: 'all_off' },
  room: null,
  master: null,
  events_ready: true,
  without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: null },
  rules: [],
  ...part,
})

const instances = (types: number[]) => types.map((instance_type, instance_number) => ({ instance_type, instance_number }))
const titles = (types: number[], mode: Parameters<typeof keyCells>[1]) => keyCells(instances(types), mode, []).map((cell) => cell.title)

test('the keys are named as they stand on the wall, a third-party button by its instance', () => {
  assert.deepEqual(titles([1, 1, 1, 1], 'four_keys'), ['K1', 'K2', 'K3', 'K4'])
  assert.deepEqual(titles([2, 1, 1], 'encoder_and_two_keys'), ['Knob', 'K3', 'K4'])
  assert.deepEqual(titles([2, 1, 1], 'encoder_with_push_and_key'), ['Knob', 'Push', 'K4'])
  assert.deepEqual(titles([3, 1, 1], undefined), ['Button 1', 'Button 2'])
})

test('a gesture outside the usual three has a line only where something is set', () => {
  const [first, second] = keyCells(instances([1, 1]), 'four_keys', [{ instance: 1, gesture: 'long_press_stop' }])
  assert.deepEqual(first.gestures.map(([gesture]) => gesture), ['short_press', 'double_press', 'long_press_start'])
  assert.deepEqual(second.gestures.at(-1)?.slice(0, 2), ['long_press_stop', 'end of a hold'])
})

test('a line says what happens and to which lamps', () => {
  const lamp = { scope: 'virtual_lamp', adapter_id: 0, id: 1 } as const
  const group = { scope: 'group', adapter_id: 0, id: 3 } as const
  const said = (action: KeyAction) => [actionText(action, names), ...targetsText(action, names)]
  assert.deepEqual(said({ kind: 'toggle', targets: [lamp, group], level: null }), ['On / off', 'floor lamp', 'kitchen'])
  assert.deepEqual(said({ kind: 'on', targets: [group], level: 127 }), ['On at 3.1 %', 'kitchen'])
  assert.deepEqual(said({ kind: 'scene', targets: [group], scene: 4 }), ['Scene «evening»', 'kitchen'])
  assert.deepEqual(said({ kind: 'on_then_off', targets: [lamp], level: null, seconds: 120 }), ['On for 2 min', 'floor lamp'])
  assert.deepEqual(said({ kind: 'all_off' }), ['All off, leaving home', 'all lamps'])
  const steps = [{ command: 'off', target: group }, { command: 'pause', pause_ms: 5 }, { command: 'max', target: group }]
  const list: KeyAction = { kind: 'commands', depends_on: null, lit: steps, dark: [], repeats: false }
  assert.deepEqual(said(list), ['3 commands', 'kitchen'])
})

const group3 = { scope: 'group', address: 3 } as const
const toggle: ButtonDeed = {
  repeats: false,
  condition: { kind: 'lamp', target: group3 },
  lit: [{ command: 'off', target: group3 }],
  dark: [{ command: 'last_active', target: group3 }],
}

test('what the button does alone is read back into the form it was written from', () => {
  const targets = [group3, { scope: 'short', address: 20 } as const]
  for (const kind of ['toggle', 'on', 'off', 'scene', 'dim', 'dim_up', 'dim_down', 'temperature', 'colour'] as const) {
    const ask = ['toggle', 'dim', 'dim_up'].includes(kind) ? group3 : null
    for (const level of ['off', 'scene', 'dim', 'dim_up', 'dim_down'].includes(kind) ? [null] : [null, 90]) {
      const mirek = kind === 'temperature' ? 250 : DEFAULT_MIREK
      const rgb: [number, number, number] = kind === 'colour' ? [254, 0, 9] : WHITE
      const simple = { kind, targets, ask, level, scene: kind === 'scene' ? 4 : 0, mirek, rgb }
      assert.deepEqual(simpleOf(deedOf(simple)), simple)
    }
  }
  assert.equal(deedText(toggle, names), 'On / off')
  assert.deepEqual(deedTargets(toggle, names), ['kitchen'])
  assert.equal(deedText(null, names), 'Nothing')
  assert.equal(deedText({ repeats: false, condition: { kind: 'always' }, lit: [{ command: 'pause', pause_ms: 1 }], dark: [] }, names), 'Nothing', 'what a good morning is without the controller')
})

test('a colour with a level is two commands to each lamp, the colour first', () => {
  const targets = [group3, { scope: 'short', address: 20 } as const]
  const warm = deedOf({ kind: 'temperature', targets, ask: null, level: 127, scene: 0, mirek: 250, rgb: WHITE })
  assert.deepEqual(warm.lit.map(({ command, target }) => [command, target]), targets.flatMap((target) => [['temperature', target], ['level', target]]))
  assert.equal(deedText(warm, names), '4000 K, 3.1 %')
})

test('a list the form has no word for stays a list', () => {
  const uneven = { ...toggle, dark: [...toggle.dark, { command: 'max', target: group3 }] }
  assert.equal(simpleOf(uneven), null)
  assert.equal(deedText(uneven, names), '3 commands')
  assert.equal(simpleOf({ ...toggle, repeats: true }), null)
})

test('the screen counts the keys that go dead or simpler before the controller is gone', () => {
  const works = row({ without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: toggle } })
  const simpler = row({ without_controller: { same: true, simpler: true, outdated: false, unknown_lamp: false, action: toggle } })
  assert.deepEqual(aloneSummary([]), { text: 'No key has an action yet.', warns: false })
  assert.deepEqual(aloneSummary([works]), { text: 'Without the controller every key works the same.', warns: false })
  assert.deepEqual(aloneSummary([works, row({}), simpler, simpler]), {
    text: 'Without the controller 1 action does nothing, 2 actions do something simpler.',
    warns: true,
  })
  const ruleOnly = row({ action: null, rules: ['guests'] })
  assert.match(aloneSummary([ruleOnly]).text, /1 action does nothing/)
})

test('the state of a group is its lamps, and nothing is said where a lamp is not known', () => {
  const lamps = { adapter: 0, power: new Map([[1, 'on'], [2, 'off'], [3, 'off'], [4, 'unknown']]), members: new Map([[0, [4, 1]], [1, [2, 3]], [2, [2, 4]], [3, []]]) }
  const group = (id: number) => isLit({ scope: 'group', adapter_id: 0, id }, lamps)
  assert.deepEqual([0, 1, 2, 3, 9].map(group), [true, false, null, null, null])
  const lamp = (id: number) => isLit({ scope: 'virtual_lamp', adapter_id: 0, id }, lamps)
  assert.deepEqual([1, 2, 4, 9].map(lamp), [true, false, null, null])
  assert.equal(isLit({ scope: 'broadcast', adapter_id: 0 }, lamps), true)
  assert.equal(isLit({ scope: 'broadcast', adapter_id: 1 }, lamps), null)
  assert.equal(isLit({ scope: 'cluster_channel', id: 1 }, lamps), null)
})

const saved = (part: Partial<NonNullable<KeyRow['without_controller']>>) =>
  row({ without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: toggle, ...part } })
const draftFrom = ({ action, room, master, without_controller: alone }: KeyRow) => ({ action, room, master, same: alone?.same ?? true, deed: alone?.action ?? null })

test('what the button will do alone is said of the draft, and a rule is not called the same', () => {
  const held = saved({})
  const said = (draft: Parameters<typeof aloneText>[0], of: KeyRow) => [aloneText(draft, of, names), aloneSentence(draft, of, names)]
  assert.deepEqual(said(draftFrom(held), held), ['The same', 'On / off, kitchen'])
  const other = { ...draftFrom(held), action: { kind: 'off', targets: [] } as KeyAction }
  assert.deepEqual(said(other, held), ['The same, once it is saved', 'The same, once it is saved'])
  const own = saved({ same: false })
  assert.equal(said({ ...draftFrom(own), same: true }, own)[0], 'The same, once it is saved')
  assert.equal(said(draftFrom(saved({ simpler: true })), saved({ simpler: true }))[0], 'On / off')
  const ruled = row({ action: null, rules: ['guests'] })
  assert.deepEqual(said(draftFrom(ruled), ruled), ['Nothing, instead of «guests»', 'Nothing, instead of «guests»'])
  assert.equal(said({ ...draftFrom(held), action: null }, held)[0], 'Nothing')
})

test('a line says what is wrong with its key', () => {
  assert.deepEqual(linePlight(saved({}), false), [])
  assert.deepEqual(linePlight({ ...saved({}), events_ready: false }, false), ['events are not set up'])
  assert.deepEqual(linePlight(row({ action: null, rules: ['guests'], events_ready: false }), false), ['events are not set up'])
  assert.deepEqual(linePlight(row({ action: null, events_ready: false }), false), [])
  const both = row({ rules: ['guests'] })
  assert.deepEqual([linePlight(both, false), linePlight(both, true)], [['both run'], []])
  assert.deepEqual(linePlight(saved({ outdated: true, unknown_lamp: true }), true).length, 2)
  assert.deepEqual([onlyAlone({ ...saved({}), action: null }), onlyAlone(saved({})), onlyAlone(row({ action: null }))], [true, false, false])
  assert.match(aloneSummary([saved({ outdated: true })]).text, /1 action is an older version/)
  const left = { ...saved({}), action: null }
  assert.deepEqual(aloneSummary([left]), { text: 'Without the controller 1 action runs that the controller does not have.', warns: true })
})

test('a colour temperature typed in kelvin is read back as it was typed', () => {
  for (const kelvin of [1000, 2700, 3000, 4000, 6500]) assert.equal(kelvinOf(mirekOf(kelvin)), kelvin)
})

test('the keys that lose something when the button acts itself are named, and only those', () => {
  const cells = keyCells([{ instance_number: 0, instance_type: 1 }, { instance_number: 1, instance_type: 1 }], 'four_keys', [])
  const rows = [
    row({}),
    { ...saved({}), gesture: 'double_press' },
    { ...saved({ simpler: true }), gesture: 'long_press_start' },
    { ...saved({}), instance: 1, action: null, rules: ['guests'] },
    { ...row({ action: null, rules: ['guests'] }), instance: 1, gesture: 'double_press' },
    { ...row({ action: null }), instance: 1, gesture: 'long_press_start' },
  ]
  assert.deepEqual(keysDoingLess(rows, cells), ['K1 press', 'K1 hold', 'K2 press twice'])
})

test('a button that acts itself shows what it sends and nothing of the controller', () => {
  const both = saved({ simpler: true, outdated: true, unknown_lamp: true })
  const [own, ...others] = ownRows([{ ...both, rules: ['guests'], events_ready: false }, row({})])
  assert.deepEqual(others, [])
  assert.deepEqual([own.action, own.rules, own.without_controller?.action], [null, [], toggle])
  assert.deepEqual(linePlight(own, true), ['names a lamp this controller does not know'])
})

test('the last command is the only one in the record, a turn of the knob counted, and only on its own row', () => {
  const alone = { same: false, simpler: false, outdated: false, unknown_lamp: false, action: null }
  const acting = row({ without_controller: { ...alone, action: { repeats: false, condition: { kind: 'always' }, lit: [], dark: [] } } })
  assert.deepEqual([1, 2].map((commands) => isLastCommand(commands, acting)), [true, false])
  assert.deepEqual([row({ without_controller: alone }), undefined].map((other) => isLastCommand(1, other)), [false, false])
})

test('a knob comes before the keys, and only a knob with a push has a second turn', () => {
  const gesturesOf = (mode: Parameters<typeof keyCells>[1]) => {
    const [knob] = keyCells(instances([2, 1, 1]), mode, [])
    return [knob.knob, knob.gestures.map(([, label]) => label)]
  }
  assert.deepEqual(gesturesOf('encoder_and_two_keys'), [true, ['turn']])
  assert.deepEqual(gesturesOf('encoder_with_push_and_key'), [true, ['turn', 'push and turn']])
  assert.deepEqual(gesturesOf(undefined), [true, ['turn']])
})

test('a turn the controller wrote is read as a turn and written the same way', () => {
  const rows = JSON.parse(readFileSync('tests/fixtures/button-frames.json', 'utf8')) as { deed: ButtonDeed }[]
  const turns = rows.map(({ deed }) => deed).filter((deed) => deed.back)
  assert.deepEqual(new Set(turns.map((deed) => turnOf(deed)?.kind)), new Set(['turn_brightness', 'turn_temperature', 'turn_colour']))
  for (const deed of turns) {
    const turn = turnOf(deed)
    assert.ok(turn)
    const again = turnDeed(turn)
    assert.deepEqual([again.condition, again.lit, again.dark], [deed.condition, deed.lit, deed.dark])
    assert.deepEqual([again.back?.lit, again.back?.dark], [deed.back?.lit, deed.back?.dark])
  }
})

test('a turn with other commands is told by their count', () => {
  const group = { scope: 'group', address: 3 } as const
  const turn = turnDeed({ kind: 'turn_brightness', targets: [group], warms: false })
  assert.equal(deedText(turn, names), 'Brightness')
  const changed = { ...turn, back: { ...turn, lit: [{ command: 'off', target: group }], dark: [], back: undefined } }
  assert.equal(turnOf(changed), null)
  assert.equal(deedText(changed, names), '3 commands')
})

test('what was just heard names the key as it stands on the wall', () => {
  assert.equal(heardText({ instance: 0, event: 'short_press' }, 'four_keys'), 'K1 short press')
  assert.equal(heardText({ instance: 0, event: 'position' }, 'encoder_with_push_and_key'), 'Knob position')
  assert.equal(heardText({ instance: 1, event: 'short_press' }, 'encoder_with_push_and_key'), 'Push short press')
  assert.equal(heardText({ instance: 2, event: 'short_press' }, 'encoder_and_two_keys'), 'K4 short press')
  assert.equal(heardText({ instance: 2, event: 'short_press' }, undefined), 'Button 2 short press')
})

const led = (verb: NonNullable<KeyRow['room']>['verb'], part: Partial<KeyRow> = {}) =>
  row({ action: { kind: 'commands', depends_on: null, lit: [], dark: [], repeats: false }, room: { room_id: 1, verb }, ...part })

test('a key of a room is called by the room and the way it works, not by the commands behind it', () => {
  const texts = (['toggle', 'on', 'off', 'usual_on', 'dim', 'dim_up', 'dim_down'] as const).map((verb) => workText(led(verb), names))
  assert.deepEqual(texts, ['Room light', 'Room light, only on', 'Room light, only off', 'Room light, usual even at night', 'Dim, other way each time', 'Dim up', 'Dim down'])
  assert.equal(workSentence(led('on'), names), 'Room light, only on, bedroom')
  assert.equal(workSentence({ action: null, room: { room_id: 7, verb: 'off' }, master: null }, names), 'Room light, only off, room 7')
  assert.equal(workSentence(row({}), names), 'All off, leaving home')
  assert.equal(workSentence(row({ action: null }), names), '')
})

test('a key of a master switch is called by it and the way it works', () => {
  const leads = (verb: 'toggle' | 'on' | 'off', master_id = 2) => row({ master: { master_id, verb } })
  assert.deepEqual((['toggle', 'on', 'off'] as const).map((verb) => workText(leads(verb), names)), ['Master switch', 'Master switch, only on', 'Master switch, only off'])
  assert.equal(workSentence(leads('off'), names), 'Master switch, only off, ground floor')
  assert.equal(workSentence(leads('on', 5), names), 'Master switch, only on, master switch 5')
  const held = { ...leads('toggle'), without_controller: { same: true, simpler: true, outdated: false, unknown_lamp: false, action: toggle } }
  assert.equal(aloneText(draftFrom(held), held, names), 'The same, usual light, in one step')
  assert.equal(aloneText({ ...draftFrom(held), master: { master_id: 5, verb: 'toggle' } }, held, names), 'The same, once it is saved')
  assert.equal(standInText(held, names), 'On / off')
  const mixed: ButtonDeed = { ...toggle, dark: [...toggle.dark, { command: 'max', target: { scope: 'broadcast' } }] }
  assert.equal(standInText({ ...held, without_controller: { ...held.without_controller, action: mixed } }, names), 'Master switch')
})

test('without the controller a key of a room lights the usual column at once', () => {
  const alone = { same: true, simpler: false, outdated: false, unknown_lamp: false, action: toggle }
  const held = led('toggle', { without_controller: alone })
  assert.equal(aloneText(draftFrom(held), held, names), 'The same, usual light, in one step')
  const less = led('toggle', { without_controller: { ...alone, simpler: true } })
  assert.equal(aloneText(draftFrom(less), less, names), 'The same, usual light, in one step')
  const dims = (['dim', 'dim_up', 'dim_down'] as const).map((verb) => led(verb, { without_controller: alone }))
  assert.deepEqual(dims.map((one) => aloneText(draftFrom(one), one, names)), ['The same', 'The same, usual light', 'The same'])
  const nights = (['good_night', 'good_morning'] as const).map((verb) => led(verb, { without_controller: alone }))
  assert.deepEqual(nights.map((one) => aloneText(draftFrom(one), one, names)), ['Off, the night does not begin', 'Nothing'])
  const house = { ...nights[0], room: { room_id: null, verb: 'good_night' as const } }
  assert.equal(aloneText(draftFrom(house), house, names), 'Off, all lamps')
  const another = { ...draftFrom(held), room: { room_id: 2, verb: 'toggle' as const } }
  assert.equal(aloneText(another, held, names), 'The same, once it is saved')
  assert.equal(aloneText({ ...draftFrom(held), action: null }, held, names), 'The same, usual light, in one step')
})

test('a list the form has no word for is called by the room it stands in for', () => {
  const step = (command: string, address: number): ButtonStep => ({ command, target: { scope: 'group', address } })
  const uneven: ButtonDeed = { repeats: true, condition: { kind: 'lamp', target: { scope: 'group', address: 3 } }, lit: [step('up', 3), step('up', 4)], dark: [step('on_and_step_up', 3)] }
  const alone = { same: true, simpler: false, outdated: false, unknown_lamp: false, action: uneven }
  assert.equal(standInText(led('dim_up', { without_controller: alone }), names), 'Dim up')
  assert.equal(standInText(led('dim_up', { without_controller: { ...alone, same: false } }), names), '3 commands')
  assert.equal(standInText(led('toggle', { without_controller: { ...alone, action: toggle } }), names), 'On / off')
  const waits: ButtonDeed = { repeats: false, condition: { kind: 'always' }, lit: [{ command: 'pause', pause_ms: 100 }], dark: [] }
  assert.equal(standInText(led('good_morning', { without_controller: { ...alone, action: waits } }), names), 'Nothing')
})

test('lamps dimmed one way are named by the action, another list by its length', () => {
  const lamp: KeyTarget = { scope: 'group', adapter_id: 0, id: 3 }
  const texts = (['dim_up', 'dim_down'] as const).map((way) => actionText(oneWayAction(way, [lamp]), names))
  assert.deepEqual(texts, ['Dim up', 'Dim down'])
  assert.equal(actionText({ kind: 'commands', depends_on: null, lit: [{ command: 'up', target: lamp }], dark: [], repeats: false }, names), '1 command')
})

test('a key asked for a room and not saved yet has work of its own', () => {
  const asked = led('toggle', { action: null, without_controller: { same: true, simpler: false, outdated: false, unknown_lamp: false, action: toggle } })
  assert.equal(onlyAlone(asked), false)
  assert.equal(onlyAlone({ ...asked, room: null }), true)
  assert.deepEqual(linePlight({ ...asked, rules: ['guests'] }, false), ['both run'])
})

test('a lamp that does not answer holds up no night, whatever it was seen doing', () => {
  assert.equal(powerForTheNight({ power: 'on', error: null }), 'on')
  assert.equal(powerForTheNight({ power: 'on', error: { code: 'no_answer' } }), 'off')
})

test('a light a master switch asks about: one that is gone is dark, a channel says for itself', () => {
  const lamp = (id: number): KeyTarget => ({ scope: 'virtual_lamp', adapter_id: 0, id })
  const group = (id: number): KeyTarget => ({ scope: 'group', adapter_id: 0, id })
  const channel = (id: number): KeyTarget => ({ scope: 'cluster_channel', id })
  const now = {
    power: new Map([[1, 'on'], [2, 'off'], [3, 'unknown']] as const),
    members: new Map([[1, [2, 1]], [2, [2, 3]], [3, []]]),
    channels: new Map([[1, true], [2, false], [3, null]]),
  }
  const said = (targets: KeyTarget[]) => targets.map((target) => burns(target, now))
  assert.deepEqual(said([lamp(1), lamp(2), lamp(3), lamp(9)]), [true, false, null, false])
  assert.deepEqual(said([group(1), group(2), group(3), group(4)]), [true, null, false, false])
  assert.deepEqual(said([channel(1), channel(2), channel(3), channel(9)]), [true, false, null, null])
})
